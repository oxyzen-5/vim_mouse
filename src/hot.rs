//! Where you usually pick, per app: the grid rings your most-used cells.
//!
//! Each grid pick is remembered against the app whose window had the focus, as an
//! offset from that window's nearer edges, so a button keeps its spot when the window
//! moves or is resized (the address bar from the left, Send from the bottom right).
//! A pick outside that window, or with no window known, is kept against the desktop
//! in screen coordinates. Nearby picks merge into one spot; older ones count for less
//! with every new pick in the same app.
//!
//! Where the accessibility tree names the element picked (Linux), the spot keeps it
//! too, so the grid can find that element again after the layout changes, and leave
//! its ring off while it is not showing. Picks on the same element merge however far
//! it has moved; a different element in the same place is a spot of its own.
//!
//! Kept next to the config, like the state file, and never leaves the machine.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config;
use crate::platform::{Elem, Point, Rect};

/// Picks this close (in pixels, per axis) are one spot.
pub const MERGE_PX: i32 = 24;
/// Spots kept per app, and apps kept; the least used go first.
const MAX_SPOTS: usize = 40;
const MAX_APPS: usize = 64;
/// Each new pick in an app multiplies the weight of its older spots by this.
const DECAY: f64 = 0.97;
/// A spot is shown once it has about two picks behind it.
pub const MIN_WEIGHT: f64 = 1.5;
/// Spots that have faded below this are forgotten.
const FORGET: f64 = 0.05;
/// The key for picks that belong to no app window.
pub const DESKTOP: &str = "";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    /// Offset from the window's left (>= 0) or right edge (< 0, -1 = its last column).
    pub x: i32,
    /// Offset from the window's top (>= 0) or bottom edge (< 0).
    pub y: i32,
    pub w: f64,
    /// The element picked there, where the accessibility tree named it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub el: Option<Elem>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct App {
    pub spots: Vec<Spot>,
    /// When the app was last picked in (the map's counter), to drop the stalest app.
    pub used: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotMap {
    pub apps: BTreeMap<String, App>,
    pub seq: u64,
    /// Changed since the last save.
    #[serde(skip)]
    pub dirty: bool,
}

pub fn hot_path() -> PathBuf {
    config::config_path().with_file_name("hotspots.yaml")
}

/// `p` as an offset from `win`'s nearer edges. A zero-size `win` keeps `p` as it is.
fn anchor((px, py): Point, win: Rect) -> (i32, i32) {
    let side = |d: i32, len: i32| if d < len / 2 || len == 0 { d } else { d - len };
    (side(px - win.x, win.w), side(py - win.y, win.h))
}

fn unanchor((ax, ay): (i32, i32), win: Rect) -> Point {
    let side = |o: i32, len: i32, a: i32| if a >= 0 || len == 0 { o + a } else { o + len + a };
    (side(win.x, win.w, ax), side(win.y, win.h, ay))
}

impl HotMap {
    pub fn load_from(path: &Path) -> HotMap {
        std::fs::read_to_string(path).ok().and_then(|t| serde_norway::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn save_to(&mut self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let tmp = path.with_extension("yaml.tmp");
        let text = serde_norway::to_string(self).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))?;
        self.dirty = false;
        Ok(())
    }

    /// Remember a pick at `p` on element `el`, if known. `focus`: the focused app and
    /// its window, if known.
    pub fn learn(&mut self, focus: Option<&(String, Rect)>, p: Point, el: Option<&Elem>) {
        let (key, win) = Self::place(focus, p);
        let (ax, ay) = anchor(p, win);
        self.seq += 1;
        let app = self.apps.entry(key.to_string()).or_default();
        app.used = self.seq;
        for s in &mut app.spots {
            s.w *= DECAY;
        }
        // the same element, wherever it was: it moved, and now it is here
        if let Some(s) = el.and_then(|e| app.spots.iter_mut().find(|s| s.el.as_ref() == Some(e))) {
            (s.x, s.y) = (ax, ay);
            s.w += 1.0;
            Self::tidy(&mut self.apps);
            self.dirty = true;
            return;
        }
        // a spot on the other side of the window's middle never merges: its sign differs;
        // nor does one that is another element
        let near = app.spots.iter_mut().find(|s| {
            (s.x - ax).abs() <= MERGE_PX
                && (s.y - ay).abs() <= MERGE_PX
                && (s.x >= 0) == (ax >= 0)
                && (s.y >= 0) == (ay >= 0)
                && (el.is_none() || s.el.is_none() || s.el.as_ref() == el)
        });
        match near {
            Some(s) => {
                if s.el.is_none() {
                    s.el = el.cloned();
                }
                // the spot drifts toward where you pick now
                let t = 1.0 / (s.w + 1.0);
                s.x += ((ax - s.x) as f64 * t).round() as i32;
                s.y += ((ay - s.y) as f64 * t).round() as i32;
                s.w += 1.0;
            }
            None => app.spots.push(Spot { x: ax, y: ay, w: 1.0, el: el.cloned() }),
        }
        Self::tidy(&mut self.apps);
        self.dirty = true;
    }

    /// The app key and window a point at `p` belongs to.
    fn place(focus: Option<&(String, Rect)>, p: Point) -> (&str, Rect) {
        match focus {
            Some((app, win)) if win.contains(p) && !app.is_empty() => (app.as_str(), *win),
            _ => (DESKTOP, Rect::default()),
        }
    }

    fn tidy(apps: &mut BTreeMap<String, App>) {
        for app in apps.values_mut() {
            app.spots.retain(|s| s.w >= FORGET);
            app.spots.sort_by(|a, b| b.w.total_cmp(&a.w));
            app.spots.truncate(MAX_SPOTS);
        }
        if apps.len() > MAX_APPS {
            if let Some(stale) = apps.iter().min_by_key(|(_, a)| a.used).map(|(k, _)| k.clone()) {
                apps.remove(&stale);
            }
        }
    }

    /// The accessibility tree named the element at `p` after the pick there was
    /// learnt: the spot at `p` (exactly, as learnt) is that element.
    pub fn name(&mut self, focus: Option<&(String, Rect)>, p: Point, el: &Elem) {
        let (key, win) = Self::place(focus, p);
        let a = anchor(p, win);
        let Some(app) = self.apps.get_mut(key) else { return };
        if app.spots.iter().any(|s| s.el.as_ref() == Some(el)) {
            return; // already known, elsewhere: the next pick there moves it
        }
        let near = app.spots.iter_mut().filter(|s| s.el.is_none()).find(|s| (s.x - a.0).abs() <= 1 && (s.y - a.1).abs() <= 1);
        if let Some(s) = near {
            s.el = Some(el.clone());
            self.dirty = true;
        }
    }

    /// Spots worth showing for `focus`, in screen coordinates, with their weights and
    /// elements: the app's own and the desktop's.
    pub fn spots(&self, focus: Option<&(String, Rect)>) -> Vec<(Point, f64, Option<Elem>)> {
        let mut out = Vec::new();
        let mut add = |key: &str, win: Rect| {
            if let Some(app) = self.apps.get(key) {
                out.extend(app.spots.iter().filter(|s| s.w >= MIN_WEIGHT).map(|s| (unanchor((s.x, s.y), win), s.w, s.el.clone())));
            }
        };
        if let Some((app, win)) = focus.filter(|(a, _)| !a.is_empty()) {
            add(app, *win);
        }
        add(DESKTOP, Rect::default());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn focus(app: &str, win: Rect) -> Option<(String, Rect)> {
        Some((app.to_string(), win))
    }

    fn send() -> Elem {
        Elem { role: 43, name: "Send".into() }
    }

    #[test]
    fn picks_on_the_same_element_merge_wherever_it_moved() {
        let mut h = HotMap::default();
        let f = focus("chat", Rect::new(0, 0, 1000, 800));
        h.learn(f.as_ref(), (100, 700), Some(&send()));
        h.learn(f.as_ref(), (400, 700), Some(&send())); // the layout changed
        let s = h.spots(f.as_ref());
        assert_eq!(s.len(), 1);
        assert_eq!((s[0].0, s[0].2.clone()), ((400, 700), Some(send())));
    }

    #[test]
    fn another_element_in_the_same_place_is_its_own_spot() {
        let mut h = HotMap::default();
        let f = focus("chat", Rect::new(0, 0, 1000, 800));
        let other = Elem { role: 43, name: "Cancel".into() };
        for _ in 0..2 {
            h.learn(f.as_ref(), (100, 700), Some(&send()));
            h.learn(f.as_ref(), (102, 700), Some(&other));
        }
        assert_eq!(h.spots(f.as_ref()).len(), 2);
        // a pick there with no name merges into the nearest, and takes nothing from it
        h.learn(f.as_ref(), (101, 700), None);
        assert_eq!(h.apps["chat"].spots.len(), 2);
    }

    #[test]
    fn a_late_name_goes_to_the_spot_learnt_at_that_point() {
        let mut h = HotMap::default();
        let f = focus("chat", Rect::new(0, 0, 1000, 800));
        h.learn(f.as_ref(), (100, 700), None);
        h.name(f.as_ref(), (300, 300), &send()); // nothing learnt there
        assert_eq!(h.apps["chat"].spots[0].el, None);
        h.name(f.as_ref(), (100, 700), &send());
        assert_eq!(h.apps["chat"].spots[0].el, Some(send()));
    }

    #[test]
    fn a_spot_shows_after_two_picks() {
        let mut h = HotMap::default();
        let f = focus("firefox", Rect::new(0, 0, 1000, 800));
        h.learn(f.as_ref(), (300, 40), None);
        assert!(h.spots(f.as_ref()).is_empty());
        h.learn(f.as_ref(), (305, 44), None);
        let s = h.spots(f.as_ref());
        assert_eq!(s.len(), 1);
        assert!((s[0].0 .0 - 302).abs() <= 3 && (s[0].0 .1 - 42).abs() <= 3, "{s:?}");
    }

    #[test]
    fn spots_follow_the_nearer_edge_when_the_window_moves_or_grows() {
        let mut h = HotMap::default();
        let small = Rect::new(100, 100, 800, 600);
        let f = focus("chat", small);
        // Send button near the bottom right, address bar near the top left
        for _ in 0..2 {
            h.learn(f.as_ref(), (850, 660), None);
            h.learn(f.as_ref(), (200, 130), None);
        }
        let big = focus("chat", Rect::new(0, 0, 1600, 1000));
        let mut got: Vec<Point> = h.spots(big.as_ref()).into_iter().map(|(p, ..)| p).collect();
        got.sort();
        assert_eq!(got, vec![(100, 30), (1550, 960)]);
    }

    #[test]
    fn apps_are_kept_apart_and_the_desktop_shows_in_every_app() {
        let mut h = HotMap::default();
        let win = Rect::new(0, 0, 1000, 700);
        let a = focus("a", win);
        let b = focus("b", win);
        for _ in 0..2 {
            h.learn(a.as_ref(), (50, 50), None);
            h.learn(None, (1500, 900), None); // a panel on the second monitor
            h.learn(a.as_ref(), (1200, 10), None); // outside a's window: the desktop's
        }
        assert_eq!(h.spots(a.as_ref()).len(), 3);
        let only_desktop: Vec<Point> = h.spots(b.as_ref()).into_iter().map(|(p, ..)| p).collect();
        assert_eq!(only_desktop.len(), 2);
        assert!(!only_desktop.contains(&(50, 50)));
    }

    #[test]
    fn old_spots_fade_and_go() {
        let mut h = HotMap::default();
        let f = focus("x", Rect::new(0, 0, 2000, 2000));
        h.learn(f.as_ref(), (10, 10), None);
        h.learn(f.as_ref(), (10, 10), None);
        for i in 0..200 {
            h.learn(f.as_ref(), (100 + (i % 10) * 60, 500), None);
        }
        assert!(!h.spots(f.as_ref()).iter().any(|(p, ..)| *p == (10, 10)));
        assert!(h.apps["x"].spots.len() <= MAX_SPOTS);
    }

    #[test]
    fn saves_and_loads() {
        let dir = std::env::temp_dir().join(format!("vim_mouse_hot_{}", std::process::id()));
        let path = dir.join("hotspots.yaml");
        assert_eq!(HotMap::load_from(&path), HotMap::default());
        let mut h = HotMap::default();
        h.learn(focus("a", Rect::new(0, 0, 100, 100)).as_ref(), (10, 90), Some(&send()));
        h.save_to(&path).unwrap();
        assert!(!h.dirty);
        assert_eq!(HotMap::load_from(&path), h);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lives_next_to_the_config() {
        assert_eq!(hot_path().parent(), config::config_path().parent());
    }
}
