//! The settings window (`vim_mouse --settings`, or the tray's "Settings…").
//!
//! It edits the config file and nothing else: Save writes the YAML, and the running
//! vim_mouse picks the change up through live reload (see `reload.rs`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32, RichText};

use crate::config::{self, Config};
use crate::keys::{norm, pretty};
use crate::render::parse_color;

/// Key names offered next to every key field (any single character works too).
const SPECIAL_KEYS: &[&str] = &[
    "space", "esc", "backspace", "enter", "tab", "shift", "shift_r", "ctrl", "ctrl_r", "alt", "alt_r", "cmd",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    General,
    Grid,
    Free,
    Theme,
}

struct App {
    path: PathBuf,
    /// What the file holds now (or would, for a missing file).
    saved: Config,
    cfg: Config,
    tab: Tab,
    /// Last save / load message, and whether it is an error.
    status: Option<(String, bool)>,
}

/// `tab`: the tab to open on (general, grid, free, look); None = general.
pub fn run(tab: Option<&str>) -> Result<(), String> {
    let tab = match tab.map(str::to_lowercase).as_deref() {
        None | Some("general") => Tab::General,
        Some("grid") => Tab::Grid,
        Some("free") => Tab::Free,
        Some("look" | "theme") => Tab::Theme,
        Some(other) => return Err(format!("unknown settings tab {other} (general, grid, free, look)")),
    };
    let path = config::config_path();
    let (saved, status) = match Config::load_from(&path) {
        Ok(c) => (c, None),
        Err(e) => (
            Config::default().validated(),
            Some((format!("could not read the config file, showing defaults; Save replaces it ({e})"), true)),
        ),
    };
    let app = App { path, cfg: saved.clone(), saved, tab, status };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("vim_mouse settings")
            .with_app_id("vim_mouse_settings")
            .with_active(true)
            .with_inner_size([620.0, 680.0])
            .with_min_inner_size([480.0, 400.0]),
        ..Default::default()
    };
    eframe::run_native("vim_mouse settings", options, Box::new(|_cc| Ok(Box::new(app)))).map_err(|e| e.to_string())
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let problems = problems(&self.cfg);
        let clashes = clashes(&self.cfg);
        let dirty = self.cfg != self.saved;

        egui::Panel::top("tabs").show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                for (tab, name) in [(Tab::General, "General"), (Tab::Grid, "Grid"), (Tab::Free, "Free mode"), (Tab::Theme, "Look")] {
                    ui.selectable_value(&mut self.tab, tab, RichText::new(name).size(15.0));
                }
            });
            ui.add_space(4.0);
        });

        egui::Panel::bottom("actions").show(ui, |ui| {
            ui.add_space(6.0);
            for p in &problems {
                ui.colored_label(Color32::from_rgb(230, 80, 80), format!("✖ {p}"));
            }
            for c in &clashes {
                ui.colored_label(Color32::from_rgb(230, 170, 40), format!("⚠ {c}"));
            }
            ui.horizontal(|ui| {
                let save = ui.add_enabled(dirty && problems.is_empty(), egui::Button::new("Save"));
                if save.clicked() {
                    self.save();
                }
                if ui.add_enabled(dirty, egui::Button::new("Revert")).on_hover_text("Undo the changes made since the last save").clicked() {
                    self.cfg = self.saved.clone();
                    self.status = None;
                }
                if ui.button("Defaults").on_hover_text("Put every setting back to its default (Save to keep it)").clicked() {
                    self.cfg = Config::default();
                    self.status = None;
                }
                ui.separator();
                match &self.status {
                    Some((msg, true)) => {
                        ui.colored_label(Color32::from_rgb(230, 80, 80), msg);
                    }
                    Some((msg, false)) if !dirty => {
                        ui.colored_label(Color32::from_rgb(80, 190, 120), msg);
                    }
                    _ if dirty => {
                        ui.weak("unsaved changes");
                    }
                    _ => {
                        ui.weak("no changes");
                    }
                }
            });
            ui.weak(format!("{}", self.path.display()));
            ui.add_space(4.0);
        });

        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                egui::Grid::new(("rows", self.tab as u8)).num_columns(2).spacing([16.0, 10.0]).striped(true).show(ui, |ui| {
                    match self.tab {
                        Tab::General => general(ui, &mut self.cfg),
                        Tab::Grid => grid(ui, &mut self.cfg),
                        Tab::Free => free(ui, &mut self.cfg),
                        Tab::Theme => theme(ui, &mut self.cfg),
                    }
                });
            });
        });
    }
}

impl App {
    fn save(&mut self) {
        match write_config(&self.path, &self.cfg) {
            Ok(()) => {
                self.saved = self.cfg.clone();
                self.status = Some(("saved · vim_mouse applies it when it is idle".into(), false));
            }
            Err(e) => self.status = Some((format!("not saved: {e}"), true)),
        }
    }
}

/// Write the whole config, through a temp file and a rename so live reload never
/// reads a half-written file.
fn write_config(path: &Path, cfg: &Config) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let tmp = path.with_extension("yaml.tmp");
    let text = format!("# vim_mouse settings (written by the settings window)\n{}", cfg.to_yaml());
    std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    if path.exists() {
        // the previous settings, one save back, in case a save goes wrong
        let _ = std::fs::copy(path, path.with_extension("yaml.bak"));
    }
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

// ---- checks ------------------------------------------------------------------------

/// Settings that cannot work; Save stays off while there are any.
fn problems(cfg: &Config) -> Vec<String> {
    let mut out = Vec::new();
    let g = &cfg.grid;
    let keys: Vec<char> = g.keys.to_lowercase().chars().collect();
    let mut uniq = keys.clone();
    uniq.sort();
    uniq.dedup();
    if uniq.len() != keys.len() {
        out.push("Grid letters: each letter may appear only once".into());
    }
    if keys.len() < g.rows.max(g.cols) {
        out.push(format!("Grid letters: {} rows / {} columns need at least {} letters", g.rows, g.cols, g.rows.max(g.cols)));
    }
    if g.subgrid_keys.chars().count() != 9 {
        out.push("3x3 keys: exactly 9 keys are needed".into());
    }
    for (name, v) in colours(cfg) {
        if parse_color(v).is_none() {
            out.push(format!("{name}: \"{v}\" is not a colour (use #rrggbb)"));
        }
    }
    out
}

fn colours(cfg: &Config) -> [(&'static str, &String); 4] {
    let t = &cfg.theme;
    [("Grid colour", &t.accent), ("Free mode colour", &t.free), ("Drag colour", &t.drag), ("Warning colour", &t.warn)]
}

/// Keys that do two things in the same mode. Allowed, but almost always a mistake.
fn clashes(cfg: &Config) -> Vec<String> {
    let g = &cfg.grid;
    let f = &cfg.free;
    let help = ("key help", cfg.hotkeys.help.clone());
    let mut grid_keys: Vec<(&str, String)> =
        vec![("click", g.click.clone()), ("undo", g.undo.clone()), ("cancel", g.cancel.clone()), ("repeat", g.repeat.clone()), ("history", g.history.clone()), ("hints", g.hints.clone()), help.clone()];
    grid_keys.extend(g.subgrid_keys.chars().map(|c| ("3x3 key", c.to_string())));
    let n = g.rows.max(g.cols);
    grid_keys.extend(g.keys.chars().take(n).map(|c| ("grid letter", c.to_string())));

    let mut free_keys: Vec<(&str, String)> = vec![
        ("left", f.left.clone()),
        ("down", f.down.clone()),
        ("up", f.up.clone()),
        ("right", f.right.clone()),
        ("slow", f.slow.clone()),
        ("slower", f.slower.clone()),
        ("left button", f.click_left.clone()),
        ("right button", f.click_right.clone()),
        ("middle button", f.click_middle.clone()),
        ("scroll up", f.scroll_up.clone()),
        ("scroll down", f.scroll_down.clone()),
        ("scroll left", f.scroll_left.clone()),
        ("scroll right", f.scroll_right.clone()),
        ("exit", f.exit.clone()),
        help,
    ];
    free_keys.extend(f.boost.iter().map(|k| ("faster", k.clone())));

    let mut out = clashes_in("Grid", &grid_keys);
    out.extend(clashes_in("Free mode", &free_keys));
    out
}

fn clashes_in(mode: &str, keys: &[(&str, String)]) -> Vec<String> {
    let mut by_key: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for (what, k) in keys {
        let k = norm(k);
        if !k.is_empty() {
            by_key.entry(k).or_default().push(what);
        }
    }
    by_key
        .into_iter()
        .filter(|(_, uses)| uses.len() > 1)
        .map(|(k, uses)| format!("{mode}: {} is used for {}", pretty(&k), uses.join(" and ")))
        .collect()
}

// ---- rows --------------------------------------------------------------------------

/// Label cell with the explanation as a tooltip and a faint second line.
fn label(ui: &mut egui::Ui, name: &str, help: &str) {
    ui.vertical(|ui| {
        ui.set_width(230.0);
        ui.label(name);
        if !help.is_empty() {
            ui.weak(RichText::new(help).size(11.5));
        }
    });
}

fn key(ui: &mut egui::Ui, name: &str, help: &str, v: &mut String) {
    label(ui, name, help);
    key_field(ui, name, v, "");
    ui.end_row();
}

fn key_field(ui: &mut egui::Ui, id: &str, v: &mut String, hint: &'static str) {
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(v).desired_width(110.0).hint_text(hint));
        // an empty combo box: just its (drawn) arrow, opening the list of named keys
        egui::ComboBox::from_id_salt(("keys", id)).width(14.0).selected_text("").show_ui(ui, |ui| {
            for k in SPECIAL_KEYS {
                ui.selectable_value(v, (*k).to_string(), pretty(k));
            }
        });
        let shown = pretty(&norm(v));
        if !v.is_empty() && shown != *v {
            ui.weak(shown);
        }
    });
}

fn ms(ui: &mut egui::Ui, name: &str, help: &str, v: &mut u64, max: u64) {
    label(ui, name, help);
    ui.add(egui::Slider::new(v, 0..=max).suffix(" ms"));
    ui.end_row();
}

fn num(ui: &mut egui::Ui, name: &str, help: &str, v: &mut f64, range: std::ops::RangeInclusive<f64>, suffix: &str, log: bool) {
    label(ui, name, help);
    ui.add(egui::Slider::new(v, range).suffix(suffix.to_string()).logarithmic(log));
    ui.end_row();
}

fn check(ui: &mut egui::Ui, name: &str, help: &str, v: &mut bool) {
    label(ui, name, help);
    ui.checkbox(v, "");
    ui.end_row();
}

fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).strong().size(15.0));
    ui.end_row();
}

// ---- tabs --------------------------------------------------------------------------

fn general(ui: &mut egui::Ui, cfg: &mut Config) {
    heading(ui, "Hotkeys (tap alone)");
    let hk = &mut cfg.hotkeys;
    key(ui, "Grid", "Tap to open the letter grid", &mut hk.grid);
    label(ui, "Grid on / off", "Tap from any mode; empty = off");
    key_field(ui, "grid_toggle", &mut hk.grid_toggle, "off");
    ui.end_row();
    key(ui, "Free mode", "Tap to move the pointer with keys", &mut hk.free);
    key(ui, "Key help", "In grid or free mode: show / hide the key sheet", &mut hk.help);

    heading(ui, "Timing");
    ms(ui, "Tap time", "A lone modifier pressed and released within this counts as a tap", &mut cfg.tap_threshold_ms, 1000);
    ms(ui, "Multi-click time", "Grid: press click again within this for a double / triple click", &mut cfg.multi_click_ms, 1000);
}

fn grid(ui: &mut egui::Ui, cfg: &mut Config) {
    let g = &mut cfg.grid;
    let letters = g.keys.chars().count().max(1);
    heading(ui, "Layout");
    label(ui, "Rows", "");
    let top = letters.max(g.rows);
    ui.add(egui::Slider::new(&mut g.rows, 1..=top));
    ui.end_row();
    label(ui, "Columns", "");
    let top = letters.max(g.cols);
    ui.add(egui::Slider::new(&mut g.cols, 1..=top));
    ui.end_row();
    label(ui, "Grid letters", "First letter picks the row, second the column");
    ui.add(egui::TextEdit::singleline(&mut g.keys).desired_width(260.0));
    ui.end_row();
    label(ui, "3x3 keys", "9 keys: left to right, top to bottom");
    ui.add(egui::TextEdit::singleline(&mut g.subgrid_keys).desired_width(120.0));
    ui.end_row();
    label(ui, "3x3 panel size", "");
    ui.add(egui::Slider::new(&mut g.subgrid_size, 9..=400).suffix(" px"));
    ui.end_row();

    heading(ui, "Keys");
    key(ui, "Click", "Press again quickly for a double / triple click", &mut g.click);
    key(ui, "Right click modifier", "Hold while pressing click", &mut g.right_click_modifier);
    key(ui, "Drag modifier", "Hold while pressing click to start a drag", &mut g.drag_modifier);
    key(ui, "Move only", "Tap: keep the pointer here and close the grid", &mut g.move_only);
    key(ui, "Next monitor", "Tap: move the grid to the next monitor", &mut g.next_monitor);
    key(ui, "Undo", "Take back the last key", &mut g.undo);
    key(ui, "Repeat", "Before a pick: redo the last action; digits first = a count (3 .)", &mut g.repeat);
    key(ui, "History", "Before a pick: the action before the last; again: all of them, numbered", &mut g.history);
    label(ui, "History size", "How many past actions the history keeps");
    ui.add(egui::Slider::new(&mut g.history_size, 1..=9));
    ui.end_row();
    label(ui, "Usual targets", "How many of your most-picked cells (for the focused app) the grid rings; 0 = off");
    ui.add(egui::Slider::new(&mut g.hot_spots, 0..=9));
    ui.end_row();
    key(ui, "Hints", "Before a pick: label every button of the window (Linux); type a label to go there", &mut g.hints);
    check(ui, "Snap to buttons", "Linux: a ring lands on the centre of the button or link under it (accessibility tree)", &mut g.snap);
    key(ui, "Cancel", "Close and put the pointer back", &mut g.cancel);

    heading(ui, "Drags");
    ms(ui, "Drag glide", "Drags move in steps so apps see them", &mut g.drag_glide_ms, 1000);
    ms(ui, "Drop wait", "Hover over the drop point before releasing", &mut g.drop_wait_ms, 1000);
}

fn free(ui: &mut egui::Ui, cfg: &mut Config) {
    let f = &mut cfg.free;
    heading(ui, "Speed");
    num(ui, "Speed", "Pointer speed with no speed keys held", &mut f.base_speed, 50.0..=5000.0, " px/s", true);
    num(ui, "Faster step", "Each faster key held adds this × speed", &mut f.boost_factor, 0.0..=10.0, "×", false);
    num(ui, "Slow factor", "Speed × this while the slow key is held (smaller = finer)", &mut f.slow_factor, 0.01..=1.0, "×", true);
    num(ui, "Slower factor", "Slow speed × this while the slower key is held with the slow key", &mut f.slower_factor, 0.01..=1.0, "×", true);
    num(ui, "Count step", "Digits, then h j k l: jump count × this (× the speed keys held)", &mut f.count_step, 1.0..=500.0, " px", true);
    label(ui, "", "");
    ui.weak(format!(
        "slower: {:.1} px/s · slow: {:.0} px/s · normal: {:.0} px/s · all faster keys: {:.0} px/s",
        f.base_speed * f.slow_factor * f.slower_factor,
        f.base_speed * f.slow_factor,
        f.base_speed,
        f.base_speed * (1.0 + f.boost_factor * f.boost.len() as f64)
    ));
    ui.end_row();
    num(ui, "Easing", "How quickly the pointer gets up to speed: 0.05 loose … 1 instant", &mut f.easing, 0.05..=1.0, "", false);
    num(ui, "Scroll speed", "", &mut f.scroll_speed, 1.0..=60.0, " notches/s", false);
    num(ui, "Auto off", "Leave free mode after this long idle; 0 = never", &mut f.auto_off_s, 0.0..=600.0, " s", false);
    label(ui, "Tick", "How often the pointer moves; smaller = smoother");
    ui.add(egui::Slider::new(&mut f.tick_ms, 1..=50).suffix(" ms"));
    ui.end_row();

    heading(ui, "Move");
    key(ui, "Left", "", &mut f.left);
    key(ui, "Down", "", &mut f.down);
    key(ui, "Up", "", &mut f.up);
    key(ui, "Right", "", &mut f.right);
    label(ui, "Faster", "Comma-separated; each one held adds speed");
    let mut boost = f.boost.join(", ");
    if ui.add(egui::TextEdit::singleline(&mut boost).desired_width(160.0)).changed() {
        f.boost = boost.split(',').map(|k| k.trim().to_string()).filter(|k| !k.is_empty()).collect();
    }
    ui.end_row();
    key(ui, "Slower", "Hold for fine moves", &mut f.slow);
    key(ui, "Slower still", "Hold with the slower key for even finer moves", &mut f.slower);

    heading(ui, "Buttons and scrolling");
    key(ui, "Left button", "Hold to drag", &mut f.click_left);
    key(ui, "Right button", "", &mut f.click_right);
    key(ui, "Middle button", "", &mut f.click_middle);
    key(ui, "Scroll up", "", &mut f.scroll_up);
    key(ui, "Scroll down", "", &mut f.scroll_down);
    key(ui, "Scroll left", "", &mut f.scroll_left);
    key(ui, "Scroll right", "", &mut f.scroll_right);
    key(ui, "Exit", "Back to idle", &mut f.exit);
}

fn theme(ui: &mut egui::Ui, cfg: &mut Config) {
    let t = &mut cfg.theme;
    heading(ui, "Colours");
    label(ui, "Style", "");
    egui::ComboBox::from_id_salt("style").selected_text(t.style.clone()).show_ui(ui, |ui| {
        ui.selectable_value(&mut t.style, "dark".to_string(), "dark");
        ui.selectable_value(&mut t.style, "light".to_string(), "light");
    });
    ui.end_row();
    colour(ui, "Grid", "Grid highlight", &mut t.accent);
    colour(ui, "Free mode", "", &mut t.free);
    colour(ui, "Drag", "", &mut t.drag);
    colour(ui, "Warning", "", &mut t.warn);

    heading(ui, "Grid");
    num(ui, "Dim", "How much the grid darkens (light style: whitens) the screen", &mut t.dim, 0.0..=1.0, "", false);
    num(ui, "Letter size", "", &mut t.label_size, 0.5..=2.0, "×", false);
    num(ui, "Letter outline", "Edge around grid letters so they read over busy pages; 0 = none", &mut t.label_outline, 0.0..=8.0, " px", false);
    ms(ui, "Pointer glide", "Glide to grid targets; 0 = jump", &mut t.animate_ms, 500);

    heading(ui, "Extras");
    check(ui, "Pointer HUD", "Ring and status chip at the pointer in free mode", &mut t.hud);
    check(ui, "Click ripples", "Ripple where a click lands", &mut t.ripples);
}

fn colour(ui: &mut egui::Ui, name: &str, help: &str, v: &mut String) {
    label(ui, name, help);
    ui.horizontal(|ui| {
        if let Some(c) = parse_color(v) {
            let mut rgb = [c.0, c.1, c.2];
            if ui.color_edit_button_srgb(&mut rgb).changed() {
                *v = format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]);
            }
        }
        ui.add(egui::TextEdit::singleline(v).desired_width(90.0));
    });
    ui.end_row();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_have_no_problems_or_clashes() {
        let d = Config::default();
        assert!(problems(&d).is_empty(), "{:?}", problems(&d));
        assert!(clashes(&d).is_empty(), "{:?}", clashes(&d));
    }

    #[test]
    fn bad_values_are_problems() {
        let mut c = Config::default();
        c.grid.keys = "abca".into();
        c.grid.subgrid_keys = "12".into();
        c.theme.accent = "nope".into();
        let p = problems(&c);
        assert_eq!(p.len(), 4, "{p:?}"); // duplicate letter, too few letters, 3x3 keys, colour
    }

    #[test]
    fn same_key_twice_in_one_mode_is_a_clash() {
        let mut c = Config::default();
        c.free.slow = "h".into(); // also "left"
        c.grid.undo = "a".into(); // also a grid letter
        let cl = clashes(&c);
        assert!(cl.iter().any(|m| m.starts_with("Free mode: h")), "{cl:?}");
        assert!(cl.iter().any(|m| m.starts_with("Grid: a")), "{cl:?}");
    }

    #[test]
    fn saved_file_reloads_to_the_same_config() {
        let dir = std::env::temp_dir().join(format!("vim_mouse_settings_{}", std::process::id()));
        let path = dir.join("sub").join("config.yaml");
        let mut c = Config::default();
        c.free.slow_factor = 0.1;
        c.theme.accent = "#123456".into();
        write_config(&path, &c).unwrap();
        assert_eq!(Config::load_from(&path).unwrap(), c);
        assert!(!path.with_extension("yaml.tmp").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
