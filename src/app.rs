//! The main loop, and the presenter that puts the controller's state on screen.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tiny_skia::Pixmap;

use crate::config::{self, Config};
use crate::hot::{self, HotMap};
use crate::controller::{Controller, Hud, Kind, Mode};
use crate::platform::{self, Event, Platform, Rect, Surface};
use crate::reload::{Change, Watcher};
use crate::state;
use crate::render::{self, Text, Theme};

/// Longest the loop sleeps with nothing scheduled (tray clicks, Ctrl+C).
const IDLE_WAIT: Duration = Duration::from_millis(100);
/// Ripple animation frame interval.
const FRAME: Duration = Duration::from_millis(16);
/// The ring of letters around the number grid breathes white → green → white
/// once per period, drawn in this many colour steps.
const PULSE_PERIOD: Duration = Duration::from_millis(1600);
const PULSE_STEPS: u32 = 12;
const PULSE_STEP: Duration = Duration::from_millis(1600 / (2 * 12));
/// The usual targets are written to disk at most this often (and on the way out).
const HOT_SAVE: Duration = Duration::from_secs(30);

pub fn run(cfg: Config) -> Result<(), String> {
    let quit = Arc::new(AtomicBool::new(false));
    {
        let quit = quit.clone();
        let _ = ctrlc::set_handler(move || quit.store(true, Ordering::SeqCst));
    }
    let mut plat = platform::open(&cfg)?;
    let mut ctl = Controller::new(&cfg, Instant::now());
    let hot_path = hot::hot_path();
    ctl.hot = HotMap::load_from(&hot_path);
    let mut hot_saved = Instant::now();
    let mut pres = Presenter::new(&cfg, plat.as_mut());
    ctl.ui.toast("vim_mouse ready · tap Left Shift: grid · tap Left Ctrl: free mode", Kind::Info, READY_TOAST_MS, Instant::now());
    let mut cfg = cfg;
    let mut watcher = Watcher::new(config::config_path(), Instant::now());
    // a config read from disk, waiting for the controller to be idle
    let mut pending: Option<Config> = None;
    // the settings and demo windows: one of each at a time
    let mut settings: Option<std::process::Child> = None;
    let mut demo: Option<std::process::Child> = None;
    first_launch(&mut demo, &mut ctl);
    let mut restart = false;
    // the tray icon's start-up animation: it starts once the tray host shows the
    // icon (GNOME takes a moment), and `tray_next` is the next check or frame
    let launched = Instant::now();
    let mut tray_start: Option<Instant> = None;
    let mut tray_next = Some(launched);

    'main: while !quit.load(Ordering::SeqCst) {
        let now = Instant::now();
        let next = [ctl.next_deadline(), pres.next_frame(&ctl), tray_next].into_iter().flatten().min();
        let timeout = next.map_or(IDLE_WAIT, |d| d.saturating_duration_since(now)).min(IDLE_WAIT);
        for ev in plat.wait(timeout) {
            let io = plat.as_mut() as &mut dyn platform::Io;
            match ev {
                Event::Key { id, phys, pressed } => ctl.on_key(id.as_deref(), phys, pressed, Instant::now(), io),
                Event::SetEnabled(on) => ctl.set_enabled(on, io),
                Event::ToggleHelp => ctl.ui.toggle_help(),
                Event::OpenSettings => open_window(&mut settings, "--settings", &mut ctl, Instant::now()),
                Event::OpenDemo => open_window(&mut demo, "--demo", &mut ctl, Instant::now()),
                Event::Restart => {
                    restart = true;
                    break 'main;
                }
                Event::Quit => break 'main,
                Event::CloseHelp => ctl.ui.hide_help(),
                Event::Snapped { id, found } => ctl.on_snapped(id, &found),
                Event::Identified { id, point, elem } => ctl.on_identified(id, point, elem),
                Event::Hints { id, targets, complete } => ctl.on_hints(id, targets, complete),
                Event::MenuOpen { id, open } => ctl.on_menu_open(id, open),
                Event::Panel { rects } => ctl.panel = rects,
            }
        }
        let now = Instant::now();
        match watcher.poll(now) {
            Some(Change::Loaded(new)) if new != cfg => pending = Some(new),
            Some(Change::Loaded(_)) => pending = None,
            Some(Change::Bad(e)) => {
                pending = None;
                eprintln!("vim_mouse: settings not applied: {e}");
                ctl.ui.toast(&format!("settings not applied: {}", first_line(&e)), Kind::Warn, 5000, now);
            }
            None => {}
        }
        // swap in a new config only between actions: mid-grid or mid-drag state
        // (and keys held right now) belong to the old key bindings
        if pending.is_some() && ctl.mode == Mode::Idle && ctl.held.is_empty() {
            cfg = pending.take().unwrap();
            let enabled = ctl.enabled;
            ctl.shutdown(plat.as_mut());
            // the repeat and history keys keep working across a reload
            let history = std::mem::take(&mut ctl.history);
            let hot = std::mem::take(&mut ctl.hot);
            ctl = Controller::new(&cfg, now);
            ctl.history = history;
            ctl.hot = hot;
            ctl.history.truncate(cfg.grid.history_size.max(1));
            ctl.set_enabled(enabled, plat.as_mut());
            pres.set_config(&cfg);
            eprintln!("vim_mouse: settings reloaded");
            ctl.ui.toast("settings reloaded", Kind::Info, 1500, now);
        }
        if tray_next.is_some_and(|at| now >= at) {
            tray_next = tray_step(&mut tray_start, launched, now, plat.as_mut());
        }
        if ctl.hot.dirty && ctl.mode == Mode::Idle && now.duration_since(hot_saved) >= HOT_SAVE {
            save_hot(&mut ctl.hot, &hot_path);
            hot_saved = now;
        }
        ctl.poll(now, plat.as_mut());
        ctl.ui.expire(now, render::RIPPLE_MS);
        pres.update(&ctl, plat.as_mut(), now);
    }
    ctl.shutdown(plat.as_mut());
    pres.hide_all();
    if ctl.hot.dirty {
        save_hot(&mut ctl.hot, &hot_path);
    }
    if restart {
        // let go of the keyboard, overlays and tray before the new copy takes them
        drop(pres);
        drop(plat);
        let args: Vec<String> = std::env::args().skip(1).collect();
        match std::process::Command::new(exe_path()?).args(&args).spawn() {
            Ok(c) => eprintln!("vim_mouse: restarting as pid {}", c.id()),
            Err(e) => return Err(format!("could not restart: {e}")),
        }
    }
    Ok(())
}

/// This program's path. On Linux, once a rebuild has replaced the file, the
/// kernel reports the old one as "<path> (deleted)"; the new file is at <path>.
fn exe_path() -> Result<std::path::PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let s = exe.to_string_lossy();
    match s.strip_suffix(" (deleted)") {
        Some(live) if std::path::Path::new(live).exists() => Ok(live.into()),
        _ => Ok(exe),
    }
}

/// How long the "vim_mouse ready" toast stays. It covers the top panel, so the
/// tray animation waits for it to go.
const READY_TOAST_MS: u64 = 2500;

/// How long after the tray host fetches the icon the animation starts (GNOME
/// fades a new icon in), how often to check for the host, and when to give up.
const TRAY_SETTLE: Duration = Duration::from_millis(600);
const TRAY_POLL: Duration = Duration::from_millis(100);
const TRAY_GIVE_UP: Duration = Duration::from_secs(10);

/// One step of the tray icon's start-up animation; returns when to step next
/// (None once it has played, or there is no tray host to see it).
fn tray_step(start: &mut Option<Instant>, launched: Instant, now: Instant, plat: &mut dyn Platform) -> Option<Instant> {
    let Some(s) = *start else {
        if plat.tray_ready() {
            let after_toast = launched + Duration::from_millis(READY_TOAST_MS + 200);
            *start = Some((now + TRAY_SETTLE).max(after_toast));
            return *start;
        }
        if now.duration_since(launched) > TRAY_GIVE_UP {
            plat.set_tray_frame(1.0);
            return None;
        }
        return Some(now + TRAY_POLL);
    };
    if now < s {
        return Some(s);
    }
    let t = now.duration_since(s).as_secs_f32() * 1000.0 / platform::icon::ANIM_MS as f32;
    plat.set_tray_frame(t.min(1.0));
    (t < 1.0).then(|| now + Duration::from_millis(platform::icon::FRAME_MS))
}

/// Start a window of this binary (`--settings`, `--demo`), unless it is open already.
fn open_window(child: &mut Option<std::process::Child>, arg: &str, ctl: &mut Controller, now: Instant) {
    if let Some(c) = child {
        if matches!(c.try_wait(), Ok(None)) {
            return; // still open
        }
    }
    let started = exe_path().and_then(|exe| std::process::Command::new(exe).arg(arg).spawn().map_err(|e| e.to_string()));
    match started {
        Ok(c) => *child = Some(c),
        Err(e) => ctl.ui.toast(&format!("could not open {}: {e}", arg.trim_start_matches('-')), Kind::Warn, 4000, now),
    }
}

/// First launch: open the demo once. Also notes the version that ran.
fn first_launch(demo: &mut Option<std::process::Child>, ctl: &mut Controller) {
    let path = state::state_path();
    let mut st = state::State::load_from(&path);
    let before = st.clone();
    if !st.demo_shown {
        open_window(demo, "--demo", ctl, Instant::now());
        st.demo_shown = true;
    }
    st.version = env!("CARGO_PKG_VERSION").to_string();
    if st != before {
        if let Err(e) = st.save_to(&path) {
            eprintln!("vim_mouse: could not save {}: {e}", path.display());
        }
    }
}

fn save_hot(h: &mut HotMap, path: &std::path::Path) {
    if let Err(e) = h.save_to(path) {
        eprintln!("vim_mouse: could not save {}: {e}", path.display());
        h.dirty = false; // try again after the next pick, not every loop
    }
}

/// The first line of an error, for a toast.
fn first_line(e: &str) -> &str {
    e.lines().next().unwrap_or(e)
}

/// Owns the overlay windows and redraws them when the state they show changes.
struct Presenter {
    cfg: Config,
    theme: Theme,
    text: Text,
    scale: f32,
    grid: Box<dyn Surface>,
    /// the grid version and pulse step last drawn
    grid_drawn: Option<(u64, u32)>,
    /// when the number grid opened: the ring around it breathes from then on
    pulse_from: Option<Instant>,
    hud: Box<dyn Surface>,
    hud_drawn: Option<(Hud, (bool, bool))>,
    help: Box<dyn Surface>,
    help_img: Option<(Pixmap, (f32, f32), f32, Option<Rect>)>,
    help_shown: bool,
    toasts: Vec<Box<dyn Surface>>,
    toasts_drawn: Option<u64>,
    ripples: Vec<Box<dyn Surface>>,
    ripples_live: usize,
}

impl Presenter {
    fn new(cfg: &Config, plat: &mut dyn Platform) -> Presenter {
        Presenter {
            cfg: cfg.clone(),
            theme: Theme::new(cfg),
            text: Text::new(),
            scale: plat.ui_scale(),
            grid: plat.new_surface(),
            grid_drawn: None,
            pulse_from: None,
            hud: plat.new_surface(),
            hud_drawn: None,
            help: plat.new_surface(),
            help_img: None,
            help_shown: false,
            toasts: Vec::new(),
            toasts_drawn: None,
            ripples: Vec::new(),
            ripples_live: 0,
        }
    }

    /// Take a reloaded config: everything drawn from the old one is drawn again.
    fn set_config(&mut self, cfg: &Config) {
        self.cfg = cfg.clone();
        self.theme = Theme::new(cfg);
        self.grid_drawn = None;
        self.hud_drawn = None;
        self.help_img = None;
        self.toasts_drawn = None;
    }

    /// When the screen next needs a redraw without any input (animations, toast expiry).
    fn next_frame(&self, ctl: &Controller) -> Option<Instant> {
        let ui = &ctl.ui;
        let ripple = ui.ripples.iter().map(|r| r.start).max().map(|_| Instant::now() + FRAME);
        let toast = ui.toasts.iter().map(|t| t.until).min();
        // the ring around the number grid breathes: redraw at its next step
        let pulse = (ctl.grid.visible && ctl.grid.cell.is_some()).then(|| Instant::now() + PULSE_STEP);
        [ripple, toast, pulse].into_iter().flatten().min()
    }

    fn monitor_at(plat: &dyn Platform, p: (i32, i32)) -> Rect {
        let mons = plat.monitors();
        mons.iter().copied().find(|m| m.contains(p)).or(mons.first().copied()).unwrap_or(Rect::new(0, 0, 1920, 1080))
    }

    fn update(&mut self, ctl: &Controller, plat: &mut dyn Platform, now: Instant) {
        self.update_grid(ctl, plat, now);
        self.update_hud(ctl, plat);
        self.update_help(ctl, plat);
        self.update_toasts(ctl, plat);
        self.update_ripples(ctl, plat, now);
    }

    fn update_grid(&mut self, ctl: &Controller, plat: &mut dyn Platform, now: Instant) {
        let g = &ctl.grid;
        if !g.visible {
            if self.grid_drawn.take().is_some() {
                self.grid.hide();
            }
            self.pulse_from = None;
            return;
        }
        // breathing: 0 (white) to 1 (green) and back, in PULSE_STEPS steps, from
        // white when the number grid opens; only a new step is drawn
        let step = if g.cell.is_some() {
            let from = *self.pulse_from.get_or_insert(now);
            let phase = now.duration_since(from).as_secs_f32() / PULSE_PERIOD.as_secs_f32();
            let v = 0.5 - 0.5 * (phase * std::f32::consts::TAU).cos();
            (v * PULSE_STEPS as f32).round() as u32
        } else {
            self.pulse_from = None;
            0
        };
        if self.grid_drawn == Some((g.version, step)) {
            return;
        }
        let ratio = plat.pixel_ratio(g.screen);
        let pulse = step as f32 / PULSE_STEPS as f32;
        let img = render::draw_grid(g, &self.theme, &self.text, ratio, plat.cursor(), pulse);
        self.grid.show(g.screen, &img);
        self.grid_drawn = Some((g.version, step));
    }

    fn update_hud(&mut self, ctl: &Controller, plat: &mut dyn Platform) {
        let Some(hud) = &ctl.ui.hud else {
            if self.hud_drawn.take().is_some() {
                self.hud.hide();
            }
            return;
        };
        let s = self.scale;
        let cursor = plat.cursor();
        let screen = Self::monitor_at(plat, cursor);
        let flip = render::hud_flip(cursor, screen, s);
        let (rx, ry) = render::hud_ring_center(flip);
        let (x, y) = (cursor.0 - (rx * s) as i32, cursor.1 - (ry * s) as i32);
        let key = (hud.clone(), flip);
        if self.hud_drawn.as_ref() != Some(&key) {
            let rect = Rect::new(x, y, (render::HUD_W * s).ceil() as i32, (render::HUD_H * s).ceil() as i32);
            let ratio = plat.pixel_ratio(rect);
            let img = render::draw_hud(hud, flip, &self.theme, &self.text, s, ratio);
            self.hud.show(rect, &img);
            self.hud_drawn = Some(key);
        } else {
            self.hud.move_to(x, y);
        }
    }

    fn update_help(&mut self, ctl: &Controller, plat: &mut dyn Platform) {
        if ctl.ui.help == self.help_shown {
            return;
        }
        self.help_shown = ctl.ui.help;
        if !self.help_shown {
            self.help.hide();
            return;
        }
        let screen = Self::monitor_at(plat, plat.cursor());
        let ratio = plat.pixel_ratio(screen);
        if self.help_img.as_ref().map(|h| h.2) != Some(ratio) {
            let close = plat.clickable_overlays();
            let (img, size, button) = render::draw_help(&self.cfg, &self.theme, &self.text, self.scale, ratio, close);
            self.help_img = Some((img, size, ratio, button));
        }
        let (img, (w, h), _, button) = self.help_img.as_ref().unwrap();
        let (w, h) = (w.ceil() as i32, h.ceil() as i32);
        let rect = Rect::new(screen.x + (screen.w - w) / 2, screen.y + (screen.h - h) / 2, w, h);
        self.help.show(rect, img);
        // the close button takes clicks; the rest of the sheet still lets them through
        self.help.set_clickable(*button);
    }

    fn update_toasts(&mut self, ctl: &Controller, plat: &mut dyn Platform) {
        let ui = &ctl.ui;
        if self.toasts_drawn == Some(ui.version) {
            return;
        }
        self.toasts_drawn = Some(ui.version);
        // the badge first, at the top; toasts stack below it
        let mut items: Vec<(&str, Kind)> = Vec::new();
        if let Some((text, kind)) = &ui.badge {
            items.push((text, *kind));
        }
        items.extend(ui.panel.iter().map(|(t, k)| (t.as_str(), *k)));
        items.extend(ui.toasts.iter().map(|t| (t.text.as_str(), t.kind)));
        while self.toasts.len() < items.len() {
            self.toasts.push(plat.new_surface());
        }
        let screen = Self::monitor_at(plat, plat.cursor());
        let mut y = screen.y + (16.0 * self.scale) as i32;
        for (i, surf) in self.toasts.iter_mut().enumerate() {
            let Some((text, kind)) = items.get(i) else {
                surf.hide();
                continue;
            };
            let probe = Rect::new(screen.x, y, 1, 1);
            let ratio = plat.pixel_ratio(probe);
            let (img, (w, h)) = render::draw_toast(text, *kind, &self.theme, &self.text, self.scale, ratio);
            let (w, h) = (w.ceil() as i32, h.ceil() as i32);
            surf.show(Rect::new(screen.x + (screen.w - w) / 2, y, w, h), &img);
            y += h + (8.0 * self.scale) as i32;
        }
    }

    fn update_ripples(&mut self, ctl: &Controller, plat: &mut dyn Platform, now: Instant) {
        let live = &ctl.ui.ripples;
        while self.ripples.len() < live.len() {
            self.ripples.push(plat.new_surface());
        }
        let s = self.scale;
        let size = (render::RIPPLE_SIZE * s).ceil() as i32;
        for (i, surf) in self.ripples.iter_mut().enumerate() {
            match live.get(i) {
                Some(r) => {
                    let t = now.duration_since(r.start).as_secs_f32() * 1000.0 / render::RIPPLE_MS as f32;
                    let rect = Rect::new(r.at.0 - size / 2, r.at.1 - size / 2, size, size);
                    let ratio = plat.pixel_ratio(rect);
                    let img = render::draw_ripple(self.theme.kind(r.kind), t, s, ratio);
                    surf.show(rect, &img);
                }
                None if i < self.ripples_live => surf.hide(),
                None => {}
            }
        }
        self.ripples_live = live.len();
    }

    fn hide_all(&mut self) {
        self.grid.hide();
        self.hud.hide();
        self.help.hide();
        for s in self.toasts.iter_mut().chain(self.ripples.iter_mut()) {
            s.hide();
        }
    }
}
