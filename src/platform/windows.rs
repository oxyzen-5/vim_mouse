//! Windows backend: a low-level keyboard hook (it sees every key and swallows
//! them while grid or free mode holds the keyboard), SendInput for the mouse,
//! layered windows for the overlays and a tray icon.
//!
//! The process is per-monitor DPI aware, so every coordinate is a physical pixel.

use super::{Button, Event, Io, Platform, Point, Rect, Surface};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EnumDisplayMonitors, GetDC,
    GetMonitorInfoW, ReleaseDC, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HDC, HMONITOR, MONITORINFO,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForSystem, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// ---------------------------------------------------------------------------
// keyboard hook (its own thread)
// ---------------------------------------------------------------------------

/// Where the hook sends key events; set once, before the hook is installed.
static KEY_TX: OnceLock<Sender<Event>> = OnceLock::new();
/// True while grid / free mode holds the keyboard: the hook swallows keys.
static GRAB: AtomicBool = AtomicBool::new(false);
/// Shift held (either hand), tracked from the hook's own events.
static SHIFT_L: AtomicBool = AtomicBool::new(false);
static SHIFT_R: AtomicBool = AtomicBool::new(false);
/// The thread that pumps the overlays and tray; woken with WM_APP on each key.
static MAIN_TID: AtomicU32 = AtomicU32::new(0);

/// Name for a virtual-key code, or None to ask the keyboard layout for a character.
fn special_name(vk: u16) -> Option<String> {
    let name = match vk {
        VK_LSHIFT => "shift",
        VK_RSHIFT => "shift_r",
        VK_LCONTROL => "ctrl",
        VK_RCONTROL => "ctrl_r",
        VK_LMENU => "alt",
        VK_RMENU => "alt_r",
        VK_LWIN => "cmd",
        VK_RWIN => "cmd_r",
        VK_SPACE => "space",
        VK_ESCAPE => "esc",
        VK_BACK => "backspace",
        VK_RETURN => "enter",
        VK_TAB => "tab",
        VK_LEFT => "left",
        VK_UP => "up",
        VK_RIGHT => "right",
        VK_DOWN => "down",
        VK_DELETE => "delete",
        VK_INSERT => "insert",
        VK_HOME => "home",
        VK_END => "end",
        VK_PRIOR => "page_up",
        VK_NEXT => "page_down",
        VK_CAPITAL => "caps_lock",
        VK_F1..=VK_F24 => return Some(format!("f{}", vk - VK_F1 + 1)),
        _ => return None,
    };
    Some(name.to_string())
}

/// The character this key types with only the current Shift state applied
/// ("/" or "?"), lowercased. Flag 0x4 keeps dead-key state untouched.
fn layout_char(vk: u32, scan: u32, shift: bool) -> Option<String> {
    let mut state = [0u8; 256];
    if shift {
        state[VK_SHIFT as usize] = 0x80;
    }
    let mut buf = [0u16; 8];
    // SAFETY: plain call with valid buffers; the layout of the foreground thread.
    let n = unsafe {
        let hkl = GetKeyboardLayout(0);
        ToUnicodeEx(vk, scan, state.as_ptr(), buf.as_mut_ptr(), buf.len() as i32, 0x4, hkl)
    };
    if n <= 0 {
        return None;
    }
    let s = String::from_utf16_lossy(&buf[..n as usize]);
    let c = s.chars().next()?;
    if c.is_control() {
        return None;
    }
    Some(c.to_lowercase().collect())
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = &*(lparam as *const KBDLLHOOKSTRUCT);
        let msg = wparam as u32;
        let pressed = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        let released = msg == WM_KEYUP || msg == WM_SYSKEYUP;
        if (pressed || released) && k.flags & LLKHF_INJECTED == 0 {
            let vk = k.vkCode as u16;
            match vk {
                VK_LSHIFT => SHIFT_L.store(pressed, Ordering::Relaxed),
                VK_RSHIFT => SHIFT_R.store(pressed, Ordering::Relaxed),
                _ => {}
            }
            let shift = SHIFT_L.load(Ordering::Relaxed) || SHIFT_R.load(Ordering::Relaxed);
            let id = special_name(vk).or_else(|| layout_char(k.vkCode, k.scanCode, shift));
            if let Some(tx) = KEY_TX.get() {
                let _ = tx.send(Event::Key { id, phys: Some(k.vkCode), pressed });
                let tid = MAIN_TID.load(Ordering::Relaxed);
                if tid != 0 {
                    PostThreadMessageW(tid, WM_APP, 0, 0); // wake `wait`
                }
            }
            if GRAB.load(Ordering::Relaxed) {
                return 1; // keep it from other apps
            }
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
}

/// Install the hook on a new thread and run its message loop. Returns the thread id.
fn start_hook_thread() -> Result<u32, String> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("vim_mouse-keyboard".into())
        .spawn(move || unsafe {
            let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), GetModuleHandleW(std::ptr::null()), 0);
            if hook.is_null() {
                let _ = tx.send(Err("could not install the keyboard hook".to_string()));
                return;
            }
            let _ = tx.send(Ok(GetCurrentThreadId()));
            let mut msg: MSG = std::mem::zeroed();
            // The hook runs inside this loop; WM_QUIT (from Drop) ends it.
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            UnhookWindowsHookEx(hook);
        })
        .map_err(|e| e.to_string())?;
    rx.recv().map_err(|e| e.to_string())?
}

// ---------------------------------------------------------------------------
// overlay windows
// ---------------------------------------------------------------------------

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn class_name() -> &'static [u16] {
    static NAME: OnceLock<Vec<u16>> = OnceLock::new();
    NAME.get_or_init(|| {
        let name = wide("vim_mouse_overlay");
        // SAFETY: registers a plain class whose procedure is DefWindowProcW.
        unsafe {
            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(DefWindowProcW),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: GetModuleHandleW(std::ptr::null()),
                hIcon: std::ptr::null_mut(),
                hCursor: std::ptr::null_mut(),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: name.as_ptr(),
            };
            RegisterClassW(&wc);
        }
        name
    })
}

/// A layered, click-through, never-activated, topmost popup window.
struct WinSurface {
    hwnd: HWND,
    visible: bool,
}

impl WinSurface {
    fn new() -> WinSurface {
        let title = wide("vim_mouse");
        // SAFETY: creates a window of our registered class on the calling thread.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                class_name().as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                GetModuleHandleW(std::ptr::null()),
                std::ptr::null(),
            )
        };
        WinSurface { hwnd, visible: false }
    }
}

impl Surface for WinSurface {
    fn show(&mut self, rect: Rect, img: &tiny_skia::Pixmap) {
        if self.hwnd.is_null() {
            return;
        }
        let (w, h) = (img.width() as i32, img.height() as i32);
        // SAFETY: standard UpdateLayeredWindow sequence; every GDI object made here is freed here.
        unsafe {
            let screen = GetDC(std::ptr::null_mut());
            let mem = CreateCompatibleDC(screen);
            let mut bmi: BITMAPINFO = std::mem::zeroed();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let dib = CreateDIBSection(screen, &bmi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
            if !dib.is_null() && !bits.is_null() {
                // premultiplied RGBA (tiny-skia) -> premultiplied BGRA (GDI)
                let dst = std::slice::from_raw_parts_mut(bits as *mut u8, (w * h * 4) as usize);
                for (d, s) in dst.chunks_exact_mut(4).zip(img.data().chunks_exact(4)) {
                    d[0] = s[2];
                    d[1] = s[1];
                    d[2] = s[0];
                    d[3] = s[3];
                }
                let old = SelectObject(mem, dib);
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                let dst_pt = POINT { x: rect.x, y: rect.y };
                let size = SIZE { cx: w, cy: h };
                let src_pt = POINT { x: 0, y: 0 };
                UpdateLayeredWindow(self.hwnd, screen, &dst_pt, &size, mem, &src_pt, 0, &blend, ULW_ALPHA);
                SelectObject(mem, old);
                DeleteObject(dib);
            }
            DeleteDC(mem);
            ReleaseDC(std::ptr::null_mut(), screen);
            if !self.visible {
                ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                self.visible = true;
            }
            SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }

    fn move_to(&mut self, x: i32, y: i32) {
        // SAFETY: moves our own window; size and z-order unchanged.
        unsafe {
            SetWindowPos(self.hwnd, std::ptr::null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }

    fn hide(&mut self) {
        if self.visible {
            // SAFETY: hides our own window.
            unsafe { ShowWindow(self.hwnd, SW_HIDE) };
            self.visible = false;
        }
    }
}

impl Drop for WinSurface {
    fn drop(&mut self) {
        if !self.hwnd.is_null() {
            // SAFETY: destroys the window this surface created.
            unsafe { DestroyWindow(self.hwnd) };
        }
    }
}

// ---------------------------------------------------------------------------
// platform
// ---------------------------------------------------------------------------

struct Tray {
    icon: tray_icon::TrayIcon,
    enabled: tray_icon::menu::CheckMenuItem,
    help: tray_icon::menu::MenuId,
    settings: tray_icon::menu::MenuId,
    demo: tray_icon::menu::MenuId,
    restart: tray_icon::menu::MenuId,
    quit: tray_icon::menu::MenuId,
}

fn make_tray() -> Result<Tray, String> {
    use tray_icon::menu::{CheckMenuItem, Menu, MenuItem};
    let enabled = CheckMenuItem::new("Enabled", true, true, None);
    let help = MenuItem::new("Key help", true, None);
    let settings = MenuItem::new("Settings…", true, None);
    let demo = MenuItem::new("Demo…", true, None);
    let restart = MenuItem::new("Restart", true, None);
    let quit = MenuItem::new("Quit", true, None);
    let menu = Menu::new();
    menu.append_items(&[&enabled, &help, &settings, &demo, &restart, &quit]).map_err(|e| e.to_string())?;
    let icon = tray_icon::Icon::from_rgba(super::icon::tray_frame(32, 0.0), 32, 32).map_err(|e| e.to_string())?;
    let tray = tray_icon::TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_icon(icon)
        .with_tooltip("vim_mouse")
        .build()
        .map_err(|e| e.to_string())?;
    Ok(Tray { icon: tray, help: help.id().clone(), settings: settings.id().clone(), demo: demo.id().clone(), restart: restart.id().clone(), quit: quit.id().clone(), enabled })
}

struct Windows {
    rx: Receiver<Event>,
    hook_tid: u32,
    tray: Option<Tray>,
}

pub fn open(_cfg: &crate::config::Config) -> Result<Box<dyn Platform>, String> {
    // SAFETY: plain Win32 calls; DPI awareness must be set before any window exists.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        MAIN_TID.store(GetCurrentThreadId(), Ordering::Relaxed);
    }
    let (tx, rx) = mpsc::channel();
    KEY_TX.set(tx).map_err(|_| "the keyboard hook is already running".to_string())?;
    let hook_tid = start_hook_thread()?;
    let tray = match make_tray() {
        Ok(t) => Some(t),
        Err(e) => {
            eprintln!("vim_mouse: no tray icon ({e}); quit with Ctrl+C");
            None
        }
    };
    Ok(Box::new(Windows { rx, hook_tid, tray }))
}

fn send_mouse(flags: MOUSE_EVENT_FLAGS, dx: i32, dy: i32, data: i32) {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT { dx, dy, mouseData: data as u32, dwFlags: flags, time: 0, dwExtraInfo: 0 },
        },
    };
    // SAFETY: one well-formed INPUT.
    unsafe { SendInput(1, &input, std::mem::size_of::<INPUT>() as i32) };
}

unsafe extern "system" fn monitor_proc(m: HMONITOR, _dc: HDC, _r: *mut RECT, data: LPARAM) -> BOOL {
    let out = &mut *(data as *mut Vec<(bool, Rect)>);
    let mut info: MONITORINFO = std::mem::zeroed();
    info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    if GetMonitorInfoW(m, &mut info) != 0 {
        let r = info.rcMonitor;
        out.push((info.dwFlags & MONITORINFOF_PRIMARY != 0, Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top)));
    }
    1
}

impl Io for Windows {
    fn cursor(&self) -> Point {
        let mut p = POINT { x: 0, y: 0 };
        // SAFETY: writes into `p`.
        unsafe { GetCursorPos(&mut p) };
        (p.x, p.y)
    }

    fn move_to(&mut self, x: i32, y: i32) {
        // SendInput gives apps real motion (drags see it); SetCursorPos then
        // fixes any rounding from the 0..65535 scale.
        // SAFETY: plain metric queries and cursor placement.
        unsafe {
            let (vx, vy) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
            let (vw, vh) = (GetSystemMetrics(SM_CXVIRTUALSCREEN).max(2), GetSystemMetrics(SM_CYVIRTUALSCREEN).max(2));
            let nx = ((x - vx) as f64 * 65535.0 / (vw - 1) as f64).round() as i32;
            let ny = ((y - vy) as f64 * 65535.0 / (vh - 1) as f64).round() as i32;
            send_mouse(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, nx, ny, 0);
            SetCursorPos(x, y);
        }
    }

    fn button(&mut self, b: Button, down: bool) {
        let flags = match (b, down) {
            (Button::Left, true) => MOUSEEVENTF_LEFTDOWN,
            (Button::Left, false) => MOUSEEVENTF_LEFTUP,
            (Button::Right, true) => MOUSEEVENTF_RIGHTDOWN,
            (Button::Right, false) => MOUSEEVENTF_RIGHTUP,
            (Button::Middle, true) => MOUSEEVENTF_MIDDLEDOWN,
            (Button::Middle, false) => MOUSEEVENTF_MIDDLEUP,
        };
        send_mouse(flags, 0, 0, 0);
    }

    fn scroll(&mut self, dx: i32, dy: i32) {
        if dy != 0 {
            send_mouse(MOUSEEVENTF_WHEEL, 0, 0, dy * WHEEL_DELTA as i32);
        }
        if dx != 0 {
            send_mouse(MOUSEEVENTF_HWHEEL, 0, 0, dx * WHEEL_DELTA as i32);
        }
    }

    fn monitors(&self) -> Vec<Rect> {
        let mut found: Vec<(bool, Rect)> = Vec::new();
        // SAFETY: the callback only pushes into `found`, which outlives the call.
        unsafe {
            EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), Some(monitor_proc), &mut found as *mut _ as LPARAM);
        }
        found.sort_by_key(|(primary, _)| !*primary); // primary first, order kept otherwise
        let out: Vec<Rect> = found.into_iter().map(|(_, r)| r).collect();
        if out.is_empty() {
            // SAFETY: plain metric queries.
            let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
            return vec![Rect::new(0, 0, w, h)];
        }
        out
    }

    fn set_grab(&mut self, on: bool) -> bool {
        // The hook sees every key either way; this only decides whether it swallows them.
        GRAB.store(on, Ordering::Relaxed);
        true
    }
}

impl Windows {
    /// Dispatch this thread's pending messages (overlay windows, tray icon).
    fn pump(&self) {
        // SAFETY: standard message pump on the thread that owns the windows.
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    fn tray_events(&self, out: &mut Vec<Event>) {
        let Some(t) = &self.tray else { return };
        while let Ok(ev) = tray_icon::menu::MenuEvent::receiver().try_recv() {
            if ev.id == *t.enabled.id() {
                out.push(Event::SetEnabled(t.enabled.is_checked()));
            } else if ev.id == t.help {
                out.push(Event::ToggleHelp);
            } else if ev.id == t.settings {
                out.push(Event::OpenSettings);
            } else if ev.id == t.demo {
                out.push(Event::OpenDemo);
            } else if ev.id == t.restart {
                    out.push(Event::Restart);
                } else if ev.id == t.quit {
                out.push(Event::Quit);
            }
        }
    }
}

impl Platform for Windows {
    fn wait(&mut self, timeout: Duration) -> Vec<Event> {
        let end = Instant::now() + timeout;
        let mut out = Vec::new();
        loop {
            self.pump();
            out.extend(self.rx.try_iter());
            self.tray_events(&mut out);
            let now = Instant::now();
            if !out.is_empty() || now >= end {
                return out;
            }
            // Sleep until a message arrives (the hook posts WM_APP per key) or 10 ms pass.
            let ms = (end - now).as_millis().clamp(1, 10) as u32;
            // SAFETY: waits on no handles, only on this thread's message queue.
            unsafe { MsgWaitForMultipleObjects(0, std::ptr::null(), 0, ms, QS_ALLINPUT) };
        }
    }

    fn new_surface(&mut self) -> Box<dyn Surface> {
        Box::new(WinSurface::new())
    }

    fn pixel_ratio(&self, _at: Rect) -> f32 {
        1.0
    }

    fn ui_scale(&self) -> f32 {
        // SAFETY: plain query.
        let dpi = unsafe { GetDpiForSystem() };
        if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
    }

    fn set_tray_frame(&mut self, t: f32) {
        let Some(tray) = &self.tray else { return };
        if let Ok(icon) = tray_icon::Icon::from_rgba(super::icon::tray_frame(32, t), 32, 32) {
            let _ = tray.icon.set_icon(Some(icon));
        }
    }
}

impl Drop for Windows {
    fn drop(&mut self) {
        GRAB.store(false, Ordering::Relaxed);
        // SAFETY: ends the hook thread's message loop; it unhooks on the way out.
        unsafe { PostThreadMessageW(self.hook_tid, WM_QUIT, 0, 0) };
    }
}
