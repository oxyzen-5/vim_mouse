//! Settings: the YAML config file and its defaults.
//! Missing entries keep their defaults; a bad file falls back to the defaults.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    /// Press + release of a lone modifier within this = a tap.
    pub tap_threshold_ms: u64,
    /// Grid: time to press Space again for a double / triple click.
    pub multi_click_ms: u64,
    pub hotkeys: Hotkeys,
    pub grid: Grid,
    pub free: Free,
    pub theme: Theme,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Hotkeys {
    /// Tapped alone (left Shift).
    pub grid: String,
    /// Tapped alone (right Shift): grid on / off from any mode. Empty = off.
    pub grid_toggle: String,
    /// Tapped alone (left Ctrl).
    pub free: String,
    /// In grid or free mode: show / hide the key sheet.
    pub help: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Grid {
    pub rows: usize,
    pub cols: usize,
    /// First key = row, second key = column.
    pub keys: String,
    /// 3x3, left to right, top to bottom.
    pub subgrid_keys: String,
    /// Size of the 3x3 panel, px.
    pub subgrid_size: u32,
    pub click: String,
    /// Hold while pressing click.
    pub right_click_modifier: String,
    /// Hold while pressing click.
    pub drag_modifier: String,
    /// Drags move in steps, not jumps, so apps see them.
    pub drag_glide_ms: u64,
    /// Hover over the drop point before releasing.
    pub drop_wait_ms: u64,
    /// Tap: keep pointer, close grid.
    pub move_only: String,
    /// Tap: next monitor.
    pub next_monitor: String,
    pub undo: String,
    pub cancel: String,
    /// Before a pick: repeat the last grid action (digits first = a count).
    pub repeat: String,
    /// Before a pick: step back to older grid actions (pressed again: all of them, numbered).
    pub history: String,
    /// How many past grid actions to keep (1 to 9; digits pick one).
    pub history_size: usize,
    /// How many of your usual targets (for the focused app) the grid rings; 0 = off.
    pub hot_spots: usize,
    /// Linux: land a ring on the centre of the button, link or tab the accessibility
    /// tree (AT-SPI) finds under it.
    pub snap: bool,
    /// Before a pick: label every clickable element of the focused window (Linux,
    /// accessibility tree); type a label to go there. Empty = off.
    pub hints: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Free {
    pub left: String,
    pub down: String,
    pub up: String,
    pub right: String,
    pub boost: Vec<String>,
    pub slow: String,
    /// Held together with `slow`: slower still (speed × slow_factor × slower_factor).
    pub slower: String,
    pub click_left: String,
    pub click_right: String,
    pub click_middle: String,
    pub scroll_up: String,
    pub scroll_down: String,
    pub scroll_left: String,
    pub scroll_right: String,
    pub exit: String,
    /// px per second.
    pub base_speed: f64,
    /// Each boost key held adds this x base speed.
    pub boost_factor: f64,
    pub slow_factor: f64,
    /// Extra factor while `slower` is held with `slow`.
    pub slower_factor: f64,
    /// Digits, then a move key: jump count × this many px (× the speed keys held).
    pub count_step: f64,
    /// 0.1 loose ... 1.0 instant.
    pub easing: f64,
    /// Notches per second.
    pub scroll_speed: f64,
    /// Leave free mode after this idle time; 0 = never.
    pub auto_off_s: f64,
    pub tick_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Theme {
    /// dark | light
    pub style: String,
    /// Grid highlight.
    pub accent: String,
    /// Free mode.
    pub free: String,
    /// Drags.
    pub drag: String,
    /// Warnings.
    pub warn: String,
    /// How much the grid darkens (or, light: whitens) the screen, 0..1.
    pub dim: f64,
    /// Grid label scale.
    pub label_size: f64,
    /// Width in px of the edge around grid letters (dark in the dark style), so
    /// they read over busy pages; 0 = none.
    pub label_outline: f64,
    /// Pointer glide to grid targets; 0 = jump.
    pub animate_ms: u64,
    /// Ring and status chip at the pointer in free mode.
    pub hud: bool,
    /// Ripple where a click lands.
    pub ripples: bool,
}

fn s(v: &str) -> String {
    v.to_string()
}

impl Default for Config {
    fn default() -> Self {
        Config {
            tap_threshold_ms: 250,
            multi_click_ms: 350,
            hotkeys: Hotkeys::default(),
            grid: Grid::default(),
            free: Free::default(),
            theme: Theme::default(),
        }
    }
}

impl Default for Hotkeys {
    fn default() -> Self {
        Hotkeys { grid: s("shift"), grid_toggle: s("shift_r"), free: s("ctrl"), help: s("?") }
    }
}

impl Default for Grid {
    fn default() -> Self {
        Grid {
            rows: 26,
            cols: 26,
            keys: s("abcdefghijklmnopqrstuvwxyz"),
            subgrid_keys: s("123456789"),
            subgrid_size: 96,
            click: s("space"),
            right_click_modifier: s("shift"),
            drag_modifier: s("alt"),
            drag_glide_ms: 120,
            drop_wait_ms: 150,
            move_only: s("alt"),
            next_monitor: s("shift"),
            undo: s("backspace"),
            cancel: s("esc"),
            repeat: s("."),
            history: s(","),
            history_size: 5,
            hot_spots: 5,
            snap: true,
            hints: s(";"),
        }
    }
}

impl Default for Free {
    fn default() -> Self {
        Free {
            left: s("h"),
            down: s("j"),
            up: s("k"),
            right: s("l"),
            boost: vec![s("s"), s("d"), s("f")],
            slow: s("a"),
            slower: s("w"),
            click_left: s("space"),
            click_right: s("r"),
            click_middle: s("e"),
            scroll_up: s("m"),
            scroll_down: s(","),
            scroll_left: s("."),
            scroll_right: s("/"),
            exit: s("esc"),
            base_speed: 900.0,
            boost_factor: 1.5,
            slow_factor: 0.25,
            slower_factor: 0.5,
            count_step: 40.0,
            easing: 0.2,
            scroll_speed: 12.0,
            auto_off_s: 0.0,
            tick_ms: 8,
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Theme {
            style: s("dark"),
            accent: s("#ffd400"),
            free: s("#00c878"),
            drag: s("#ff8c00"),
            warn: s("#e04848"),
            dim: 0.3,
            label_size: 1.0,
            label_outline: 3.0,
            animate_ms: 80,
            hud: true,
            ripples: true,
        }
    }
}

/// `$VIM_MOUSE_CONFIG`, else the platform's config folder + vim_mouse/config.yaml.
pub fn config_path() -> PathBuf {
    if let Some(p) = std::env::var_os("VIM_MOUSE_CONFIG") {
        return PathBuf::from(p);
    }
    default_config_path()
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn default_config_path() -> PathBuf {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home().join("AppData").join("Roaming"))
    } else if cfg!(target_os = "macos") {
        home().join("Library").join("Application Support")
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home().join(".config"))
    };
    base.join("vim_mouse").join("config.yaml")
}

impl Config {
    /// Read the config file if there is one; warn and use defaults for anything unusable.
    pub fn load() -> Config {
        let path = config_path();
        Config::load_from(&path).unwrap_or_else(|e| {
            eprintln!("vim_mouse: ignoring bad config {}: {e}", path.display());
            Config::default().validated()
        })
    }

    /// The config at `path`, validated; defaults if there is no file.
    /// Err only when the file is there but cannot be read or parsed.
    pub fn load_from(path: &Path) -> Result<Config, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => Config::from_yaml(&text).map(Config::validated),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default().validated()),
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn from_yaml(text: &str) -> Result<Config, String> {
        if text.trim().is_empty() {
            return Ok(Config::default());
        }
        serde_norway::from_str(text).map_err(|e| e.to_string())
    }

    pub fn to_yaml(&self) -> String {
        serde_norway::to_string(self).unwrap_or_default()
    }

    /// Replace settings that cannot work with their defaults, saying so.
    pub fn validated(mut self) -> Config {
        let d = Grid::default();
        let g = &mut self.grid;
        let keys: Vec<char> = g.keys.to_lowercase().chars().collect();
        let mut uniq = keys.clone();
        uniq.sort();
        uniq.dedup();
        if g.rows == 0 || g.cols == 0 || keys.len() < g.rows.max(g.cols) || uniq.len() != keys.len() {
            eprintln!("vim_mouse: grid.keys must be unique and cover rows and cols; using defaults");
            g.rows = d.rows;
            g.cols = d.cols;
            g.keys = d.keys.clone();
        }
        if g.subgrid_keys.chars().count() != 9 {
            eprintln!("vim_mouse: grid.subgrid_keys needs 9 keys; using defaults");
            g.subgrid_keys = d.subgrid_keys;
        }
        if g.subgrid_size < 9 {
            g.subgrid_size = d.subgrid_size;
        }
        if !(1..=9).contains(&g.history_size) {
            eprintln!("vim_mouse: grid.history_size must be 1 to 9; using {}", g.history_size.clamp(1, 9));
            g.history_size = g.history_size.clamp(1, 9);
        }
        if g.hot_spots > 9 {
            eprintln!("vim_mouse: grid.hot_spots must be 0 to 9; using 9");
            g.hot_spots = 9;
        }
        if self.free.tick_ms == 0 {
            self.free.tick_ms = Free::default().tick_ms;
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_file_keeps_other_defaults() {
        let c = Config::from_yaml("grid:\n  rows: 10\nfree:\n  base_speed: 500\n").unwrap();
        assert_eq!(c.grid.rows, 10);
        assert_eq!(c.grid.cols, 26);
        assert_eq!(c.free.base_speed, 500.0);
        assert_eq!(c.free.left, "h");
        assert_eq!(c.theme, Theme::default());
    }

    #[test]
    fn default_round_trips_through_yaml() {
        let d = Config::default();
        assert_eq!(Config::from_yaml(&d.to_yaml()).unwrap(), d);
    }

    #[test]
    fn example_config_is_the_defaults() {
        let text = include_str!("../config.example.yaml");
        assert_eq!(Config::from_yaml(text).unwrap(), Config::default());
    }

    #[test]
    fn bad_grid_keys_fall_back() {
        let mut c = Config::default();
        c.grid.keys = "aab".into();
        c.grid.subgrid_keys = "12".into();
        let c = c.validated();
        assert_eq!(c.grid.keys, Grid::default().keys);
        assert_eq!(c.grid.subgrid_keys, "123456789");
    }

    #[test]
    fn load_from_reports_bad_files_and_defaults_missing_ones() {
        let dir = std::env::temp_dir().join(format!("vim_mouse_cfg_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.yaml");
        let _ = std::fs::remove_file(&path);
        assert_eq!(Config::load_from(&path).unwrap(), Config::default());
        std::fs::write(&path, "free:\n  slow_factor: 0.1\n").unwrap();
        assert_eq!(Config::load_from(&path).unwrap().free.slow_factor, 0.1);
        std::fs::write(&path, "free: [not, a, map\n").unwrap();
        assert!(Config::load_from(&path).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_file_is_defaults() {
        assert_eq!(Config::from_yaml("\n").unwrap(), Config::default());
    }
}
