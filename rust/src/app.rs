//! The main loop, and the presenter that puts the controller's state on screen.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tiny_skia::Pixmap;

use crate::config::Config;
use crate::controller::{Controller, Hud, Kind};
use crate::platform::{self, Event, Platform, Rect, Surface};
use crate::render::{self, Text, Theme};

/// Longest the loop sleeps with nothing scheduled (tray clicks, Ctrl+C).
const IDLE_WAIT: Duration = Duration::from_millis(100);
/// Ripple animation frame interval.
const FRAME: Duration = Duration::from_millis(16);

pub fn run(cfg: Config) -> Result<(), String> {
    let quit = Arc::new(AtomicBool::new(false));
    {
        let quit = quit.clone();
        let _ = ctrlc::set_handler(move || quit.store(true, Ordering::SeqCst));
    }
    let mut plat = platform::open(&cfg)?;
    let mut ctl = Controller::new(&cfg, Instant::now());
    let mut pres = Presenter::new(&cfg, plat.as_mut());
    ctl.ui.toast("vim_mouse ready · tap Left Shift: grid · tap Left Ctrl: free mode", Kind::Info, 2500, Instant::now());

    'main: while !quit.load(Ordering::SeqCst) {
        let now = Instant::now();
        let next = [ctl.next_deadline(), pres.next_frame(&ctl)].into_iter().flatten().min();
        let timeout = next.map_or(IDLE_WAIT, |d| d.saturating_duration_since(now)).min(IDLE_WAIT);
        for ev in plat.wait(timeout) {
            let io = plat.as_mut() as &mut dyn platform::Io;
            match ev {
                Event::Key { id, phys, pressed } => ctl.on_key(id.as_deref(), phys, pressed, Instant::now(), io),
                Event::SetEnabled(on) => ctl.set_enabled(on, io),
                Event::ToggleHelp => ctl.ui.toggle_help(),
                Event::Quit => break 'main,
            }
        }
        let now = Instant::now();
        ctl.poll(now, plat.as_mut());
        ctl.ui.expire(now, render::RIPPLE_MS);
        pres.update(&ctl, plat.as_mut(), now);
    }
    ctl.shutdown(plat.as_mut());
    pres.hide_all();
    Ok(())
}

/// Owns the overlay windows and redraws them when the state they show changes.
struct Presenter {
    cfg: Config,
    theme: Theme,
    text: Text,
    scale: f32,
    grid: Box<dyn Surface>,
    grid_drawn: Option<u64>,
    hud: Box<dyn Surface>,
    hud_drawn: Option<(Hud, (bool, bool))>,
    help: Box<dyn Surface>,
    help_img: Option<(Pixmap, (f32, f32), f32)>,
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

    /// When the screen next needs a redraw without any input (animations, toast expiry).
    fn next_frame(&self, ctl: &Controller) -> Option<Instant> {
        let ui = &ctl.ui;
        let ripple = ui.ripples.iter().map(|r| r.start).max().map(|_| Instant::now() + FRAME);
        let toast = ui.toasts.iter().map(|t| t.until).min();
        [ripple, toast].into_iter().flatten().min()
    }

    fn monitor_at(plat: &dyn Platform, p: (i32, i32)) -> Rect {
        let mons = plat.monitors();
        mons.iter().copied().find(|m| m.contains(p)).or(mons.first().copied()).unwrap_or(Rect::new(0, 0, 1920, 1080))
    }

    fn update(&mut self, ctl: &Controller, plat: &mut dyn Platform, now: Instant) {
        self.update_grid(ctl, plat);
        self.update_hud(ctl, plat);
        self.update_help(ctl, plat);
        self.update_toasts(ctl, plat);
        self.update_ripples(ctl, plat, now);
    }

    fn update_grid(&mut self, ctl: &Controller, plat: &mut dyn Platform) {
        let g = &ctl.grid;
        if !g.visible {
            if self.grid_drawn.take().is_some() {
                self.grid.hide();
            }
            return;
        }
        if self.grid_drawn == Some(g.version) {
            return;
        }
        let ratio = plat.pixel_ratio(g.screen);
        let img = render::draw_grid(g, &self.theme, &self.text, ratio, plat.cursor());
        self.grid.show(g.screen, &img);
        self.grid_drawn = Some(g.version);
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
            let (img, size) = render::draw_help(&self.cfg, &self.theme, &self.text, self.scale, ratio);
            self.help_img = Some((img, size, ratio));
        }
        let (img, (w, h), _) = self.help_img.as_ref().unwrap();
        let (w, h) = (w.ceil() as i32, h.ceil() as i32);
        let rect = Rect::new(screen.x + (screen.w - w) / 2, screen.y + (screen.h - h) / 2, w, h);
        self.help.show(rect, img);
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
