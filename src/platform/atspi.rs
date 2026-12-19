//! AT-SPI (the Linux accessibility bus): which clickable element is under a point.
//!
//! Questions, all answered later as events, so a slow or hung app never holds up
//! the grid:
//! - `Job::Identify`: which element is at the point a grid pick just landed on, so the
//!   spot can remember it (a role and a name: "push button Send").
//! - `Job::Snap`, as the grid opens with usual targets ringed: what is under each
//!   ring now, and for a spot with a remembered element that is no longer there,
//!   where it went (a bounded walk of the window's tree) or that it is not showing.
//!
//! One worker thread owns the D-Bus connection (zbus on a small tokio runtime, as the
//! tray's is) and answers only the newest question of each kind. Every call has a timeout.
//!
//! - `Job::Hints`: every clickable element showing in the focused window, and the
//!   desktop panel's buttons (on GNOME, the top bar's menus and tray icons), which
//!   the overlay draws over.
//! - `Job::Panel`, as the grid or free mode opens: where the panel's buttons are, so
//!   a click on one lets go of the keyboard first (the menu it opens takes it).
//! - `Job::MenuOpen`, when the keyboard could not be taken: whether a GNOME Shell
//!   menu is open (it keeps the keyboard while it is), to say so.
//!
//! What an app exposes is up to the app: GTK and Qt apps answer at once; Chromium
//! and Electron apps (Chrome, VS Code, Slack) show only their window until
//! accessibility is turned on for them (`--force-renderer-accessibility`, or the
//! desktop's screen reader setting).

use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use zbus::zvariant::{DynamicType, OwnedObjectPath, Type};
use zbus::Connection;

use super::{Elem, Event, Found, Point, Rect};

/// Longest one D-Bus call may take, and one whole question.
const CALL: Duration = Duration::from_millis(250);
const JOB: Duration = Duration::from_millis(800);
/// After the bus could not be reached, wait this long before trying again.
const RETRY: Duration = Duration::from_secs(10);
/// How deep a hit test walks (window → panel → … → button).
const MAX_DEPTH: usize = 24;
/// Most elements one search for moved targets reads before giving up.
const WALK_BUDGET: usize = 400;
/// Hint mode reads more of the tree, for longer, and labels what it found by then.
const HINT_BUDGET: usize = 3000;
const HINT_TIME: Duration = Duration::from_millis(1500);
/// Panel buttons read at most this many elements of the shell's tree.
const PANEL_BUDGET: usize = 600;
/// AT-SPI role of a menu: what GNOME Shell's top bar buttons and tray icons are.
const ROLE_MENU: u32 = 33;
/// AT-SPI role of a menu's item: one showing means a shell menu is open.
const ROLE_MENU_ITEM: u32 = 35;
/// A panel button is no taller than this; a menu that is open is not one.
const PANEL_MAX_H: i32 = 100;
/// The SHOWING bit of the AT-SPI state set (state 25, in the first word).
const SHOWING: u32 = 1 << 25;

const NULL: &str = "/org/a11y/atspi/null";
const ROOT: &str = "/org/a11y/atspi/accessible/root";
const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const COMPONENT: &str = "org.a11y.atspi.Component";
const ACTION: &str = "org.a11y.atspi.Action";
/// GetExtents / GetAccessibleAtPoint in screen coordinates.
const SCREEN: u32 = 0;

/// One question about the app with process `pid`, whose focused window is `win`.
pub enum Job {
    Snap { id: u64, pid: u32, win: Rect, targets: Vec<(Point, Option<Elem>)> },
    Identify { id: u64, pid: u32, win: Rect, point: Point },
    /// `focus`: the focused app's process and window, when known.
    Hints { id: u64, focus: Option<(u32, Rect)> },
    MenuOpen { id: u64 },
    Panel,
}

pub struct Snapper {
    jobs: Sender<Job>,
}

impl Snapper {
    /// Start the worker; it connects on the first question. Answers go to `out`.
    pub fn spawn(out: Sender<Event>) -> Option<Snapper> {
        let (jobs, rx) = channel();
        std::thread::Builder::new().name("vim_mouse-atspi".into()).spawn(move || worker(rx, out)).ok()?;
        Some(Snapper { jobs })
    }

    pub fn ask(&self, job: Job) {
        let _ = self.jobs.send(job);
    }
}

fn worker(rx: Receiver<Job>, out: Sender<Event>) {
    let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
    let mut bus = Bus { conn: None, failed: None, apps: HashMap::new(), shell: None };
    while let Ok(first) = rx.recv() {
        // only the newest question of each kind matters: the grid has moved on
        let (mut snap, mut ident, mut hints, mut menu, mut panel) = (None, None, None, None, None);
        for job in std::iter::once(first).chain(rx.try_iter()) {
            match job {
                Job::Snap { .. } => snap = Some(job),
                Job::Identify { .. } => ident = Some(job),
                Job::Hints { .. } => hints = Some(job),
                Job::MenuOpen { .. } => menu = Some(job),
                Job::Panel => panel = Some(job),
            }
        }
        // a short answer someone waits for first, then what is on screen: hints, the rings
        for job in [menu, panel, hints, snap, ident].into_iter().flatten() {
            let ev = match job {
                Job::Snap { id, pid, win, targets } => {
                    let n = targets.len();
                    let found = rt
                        .block_on(async { tokio::time::timeout(JOB, bus.snap(pid, win, &targets)).await.ok() })
                        .unwrap_or_else(|| vec![Found::Unknown; n]);
                    Event::Snapped { id, found }
                }
                Job::Identify { id, pid, win, point } => {
                    let elem = rt
                        .block_on(async { tokio::time::timeout(JOB, bus.identify(pid, win, point)).await.ok() })
                        .flatten();
                    Event::Identified { id, point, elem }
                }
                Job::Hints { id, focus } => {
                    // the walk stops itself on time; this only guards a hung connect
                    let found = rt.block_on(async { tokio::time::timeout(HINT_TIME + JOB * 2, bus.hints(focus)).await.ok() });
                    let (targets, complete) = found.flatten().unwrap_or((Vec::new(), false));
                    Event::Hints { id, targets, complete }
                }
                Job::MenuOpen { id } => {
                    let open = rt.block_on(async { tokio::time::timeout(JOB, bus.menu_open()).await.ok() });
                    Event::MenuOpen { id, open: open.unwrap_or(false) }
                }
                Job::Panel => {
                    let found = rt.block_on(async { tokio::time::timeout(HINT_TIME, bus.panel()).await.ok() });
                    Event::Panel { rects: found.unwrap_or_default() }
                }
            };
            if out.send(ev).is_err() {
                return;
            }
        }
    }
}

struct Bus {
    conn: Option<Connection>,
    failed: Option<Instant>,
    /// Process id → the app's name on the accessibility bus.
    apps: HashMap<u32, String>,
    /// GNOME Shell's root, once found.
    shell: Option<Node>,
}

/// An element: its bus name and object path.
type Node = (String, String);

async fn call<B, R>(c: &Connection, dest: &str, path: &str, iface: &str, method: &str, body: &B) -> Option<R>
where
    B: serde::Serialize + DynamicType,
    R: serde::de::DeserializeOwned + Type,
{
    let msg = tokio::time::timeout(CALL, c.call_method(Some(dest), path, Some(iface), method, body)).await.ok()?.ok()?;
    msg.body().deserialize::<R>().ok()
}

async fn extents(c: &Connection, n: &Node) -> Option<Rect> {
    let (x, y, w, h): (i32, i32, i32, i32) = call(c, &n.0, &n.1, COMPONENT, "GetExtents", &SCREEN).await?;
    (w > 0 && h > 0).then_some(Rect::new(x, y, w, h))
}

/// Its role and name; None for an unnamed element (an icon button with no label),
/// which is too easy to mistake for another one.
async fn elem(c: &Connection, n: &Node) -> Option<Elem> {
    let role: u32 = call(c, &n.0, &n.1, ACCESSIBLE, "GetRole", &()).await?;
    let name: zbus::zvariant::OwnedValue =
        call(c, &n.0, &n.1, "org.freedesktop.DBus.Properties", "Get", &(ACCESSIBLE, "Name")).await?;
    let name = String::try_from(name).ok()?.trim().to_string();
    (!name.is_empty()).then_some(Elem { role, name })
}

async fn children(c: &Connection, n: &Node) -> Vec<Node> {
    let list: Option<Vec<(String, OwnedObjectPath)>> = call(c, &n.0, &n.1, ACCESSIBLE, "GetChildren", &()).await;
    list.unwrap_or_default().into_iter().map(|(d, p)| (d, p.as_str().to_string())).filter(|(d, p)| !d.is_empty() && p != NULL).collect()
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

impl Bus {
    async fn connect(&mut self) -> Option<Connection> {
        if let Some(c) = &self.conn {
            return Some(c.clone());
        }
        if self.failed.is_some_and(|t| t.elapsed() < RETRY) {
            return None;
        }
        let conn = async {
            let session = Connection::session().await.ok()?;
            let addr: String = call(&session, "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus", "GetAddress", &()).await?;
            let b = zbus::connection::Builder::address(addr.as_str()).ok()?;
            tokio::time::timeout(CALL * 2, b.build()).await.ok()?.ok()
        }
        .await;
        match conn {
            Some(c) => {
                self.conn = Some(c.clone());
                self.failed = None;
                Some(c)
            }
            None => {
                eprintln!("vim_mouse: the accessibility bus is not reachable; rings stay where you picked");
                self.failed = Some(Instant::now());
                None
            }
        }
    }

    /// The app with process `pid` on the bus; the list is read again when it is not known.
    async fn app(&mut self, c: &Connection, pid: u32) -> Option<String> {
        if let Some(name) = self.apps.get(&pid) {
            return Some(name.clone());
        }
        let list: Vec<(String, OwnedObjectPath)> =
            call(c, "org.a11y.atspi.Registry", ROOT, ACCESSIBLE, "GetChildren", &()).await?;
        self.apps.clear();
        for (name, _) in list {
            let p: Option<u32> = call(
                c,
                "org.freedesktop.DBus",
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "GetConnectionUnixProcessID",
                &name.as_str(),
            )
            .await;
            if let Some(p) = p {
                self.apps.entry(p).or_insert(name);
            }
        }
        self.apps.get(&pid).cloned()
    }

    /// The app's top-level window that is the focused one: the frame closest to `win`.
    async fn frame(&mut self, pid: u32, win: Rect) -> Option<(Connection, Node)> {
        let c = self.connect().await?;
        let app = self.app(&c, pid).await?;
        let root = (app, ROOT.to_string());
        let frames = children(&c, &root).await;
        if frames.is_empty() {
            self.apps.remove(&pid); // gone or restarted: look it up again next time
            return None;
        }
        let mut best: Option<(Node, i64)> = None;
        for f in frames {
            let Some(r) = extents(&c, &f).await else { continue };
            let off = |a: i32, b: i32| (a - b).unsigned_abs() as i64;
            let d = off(r.x, win.x) + off(r.y, win.y) + off(r.w, win.w) + off(r.h, win.h);
            if best.as_ref().is_none_or(|(_, bd)| d < *bd) {
                best = Some((f, d));
            }
        }
        best.map(|(f, _)| (c, f))
    }

    /// The focused window's clickable elements, then the panel's buttons.
    async fn hints(&mut self, focus: Option<(u32, Rect)>) -> Option<(Vec<(Rect, Option<Elem>)>, bool)> {
        let c = self.connect().await?;
        let (mut out, complete) = match focus {
            Some((pid, win)) => match self.frame(pid, win).await {
                Some((c, frame)) => clickables(&c, &frame, win).await,
                None => (Vec::new(), true),
            },
            None => (Vec::new(), true),
        };
        if let Some(shell) = self.shell(&c).await {
            let found = panel_buttons(&c, &shell).await;
            if found.is_empty() {
                self.shell = None; // restarted, or no panel: look it up again next time
            }
            out.extend(found);
        }
        Some((out, complete))
    }

    /// Where the panel's buttons are.
    async fn panel(&mut self) -> Vec<Rect> {
        let Some(c) = self.connect().await else { return Vec::new() };
        let Some(shell) = self.shell(&c).await else { return Vec::new() };
        let found = panel_buttons(&c, &shell).await;
        if found.is_empty() {
            self.shell = None;
        }
        found.into_iter().map(|(r, _)| r).collect()
    }

    /// A GNOME Shell menu is open: one of its menu items is showing.
    async fn menu_open(&mut self) -> bool {
        let Some(c) = self.connect().await else { return false };
        let Some(shell) = self.shell(&c).await else { return false };
        menu_item_showing(&c, &shell).await
    }

    /// GNOME Shell's root on the bus: it draws the top bar. It registers even with
    /// the desktop's accessibility setting off.
    async fn shell(&mut self, c: &Connection) -> Option<Node> {
        if let Some(n) = &self.shell {
            return Some(n.clone());
        }
        let list: Vec<(String, OwnedObjectPath)> =
            call(c, "org.a11y.atspi.Registry", ROOT, ACCESSIBLE, "GetChildren", &()).await?;
        for (dest, _) in list {
            let name: Option<zbus::zvariant::OwnedValue> =
                call(c, &dest, ROOT, "org.freedesktop.DBus.Properties", "Get", &(ACCESSIBLE, "Name")).await;
            if name.and_then(|n| String::try_from(n).ok()).as_deref() == Some("gnome-shell") {
                self.shell = Some((dest, ROOT.to_string()));
                return self.shell.clone();
            }
        }
        None
    }

    async fn identify(&mut self, pid: u32, win: Rect, p: Point) -> Option<Elem> {
        let (c, frame) = self.frame(pid, win).await?;
        let (node, _) = hit(&c, &frame, p).await.found?;
        elem(&c, &node).await
    }

    async fn snap(&mut self, pid: u32, win: Rect, targets: &[(Point, Option<Elem>)]) -> Vec<Found> {
        let mut out = vec![Found::Unknown; targets.len()];
        let Some((c, frame)) = self.frame(pid, win).await else { return out };
        let mut missing = Vec::new();
        let mut exposes = false;
        for (i, (p, want)) in targets.iter().enumerate() {
            let h = hit(&c, &frame, *p).await;
            exposes |= h.exposes;
            match (want, h.found) {
                (None, Some((_, r))) => out[i] = Found::At(r),
                (None, None) => {}
                (Some(w), found) => {
                    let here = match &found {
                        Some((node, _)) => elem(&c, node).await.as_ref() == Some(w),
                        None => false,
                    };
                    match found {
                        Some((_, r)) if here => out[i] = Found::At(r),
                        _ => missing.push(i),
                    }
                }
            }
        }
        if missing.is_empty() || !exposes {
            return out; // an app that shows nothing inside its window: nothing is gone
        }
        let wanted: Vec<&Elem> = missing.iter().filter_map(|&i| targets[i].1.as_ref()).collect();
        let (seen, complete) = walk(&c, &frame, win, &wanted).await;
        for &i in &missing {
            let (p, Some(w)) = &targets[i] else { continue };
            let dist = |r: &Rect| ((r.x + r.w / 2 - p.0) as i64).pow(2) + ((r.y + r.h / 2 - p.1) as i64).pow(2);
            let near = seen.iter().filter(|(e, _)| e == w).map(|(_, r)| *r).min_by_key(dist);
            out[i] = match near {
                Some(r) => Found::At(r),
                None if complete => Found::Gone,
                None => Found::Unknown,
            };
        }
        out
    }
}

struct Hit {
    /// The deepest clickable element under the point, and its extents.
    found: Option<(Node, Rect)>,
    /// The window answered with anything inside it at all.
    exposes: bool,
}

/// Walk down from `frame` to the deepest element under `p` that can be clicked (has actions).
async fn hit(c: &Connection, frame: &Node, (x, y): Point) -> Hit {
    let mut cur = frame.clone();
    let mut out = Hit { found: None, exposes: false };
    for _ in 0..MAX_DEPTH {
        let next: Option<(String, OwnedObjectPath)> =
            call(c, &cur.0, &cur.1, COMPONENT, "GetAccessibleAtPoint", &(x, y, SCREEN)).await;
        let Some((dest, path)) = next else { break };
        let next = (dest, path.as_str().to_string());
        if next.1 == NULL || next == cur || next.0.is_empty() {
            break;
        }
        out.exposes = true;
        cur = next;
        let Some(r) = extents(c, &cur).await else { continue };
        if !r.contains((x, y)) {
            continue;
        }
        let ifaces: Vec<String> = call(c, &cur.0, &cur.1, ACCESSIBLE, "GetInterfaces", &()).await.unwrap_or_default();
        if ifaces.iter().any(|i| i == ACTION) {
            out.found = Some((cur.clone(), r));
        }
    }
    out
}

/// Read the window's tree, breadth first, through branches that overlap it, and keep
/// the elements named like one of `wanted`, with their extents. `complete`: the whole
/// tree was read, so one not found is not showing.
async fn walk(c: &Connection, frame: &Node, win: Rect, wanted: &[&Elem]) -> (Vec<(Elem, Rect)>, bool) {
    let mut seen = Vec::new();
    let mut queue = std::collections::VecDeque::from([frame.clone()]);
    let mut read = 0;
    while let Some(node) = queue.pop_front() {
        if read >= WALK_BUDGET {
            return (seen, false);
        }
        let kids = children(c, &node).await;
        // the children's details at once: one round trip's wait, not one per child
        let mut set = tokio::task::JoinSet::new();
        for (i, kid) in kids.iter().enumerate() {
            let (c, kid) = (c.clone(), kid.clone());
            set.spawn(async move { (i, extents(&c, &kid).await, elem(&c, &kid).await) });
        }
        let mut info = Vec::new();
        while let Some(Ok(r)) = set.join_next().await {
            info.push(r);
        }
        info.sort_by_key(|(i, ..)| *i);
        for (i, r, e) in info {
            read += 1;
            let Some(r) = r.filter(|r| overlaps(*r, win)) else { continue };
            if let Some(e) = e.filter(|e| wanted.contains(&e)) {
                seen.push((e, r));
            }
            queue.push_back(kids[i].clone());
        }
    }
    (seen, true)
}

/// Every clickable element showing in the window (read breadth first, children at
/// once), with its extents and name. Stops at `HINT_BUDGET` elements or `HINT_TIME`;
/// `complete` says it read the whole tree.
async fn clickables(c: &Connection, frame: &Node, win: Rect) -> (Vec<(Rect, Option<Elem>)>, bool) {
    let deadline = Instant::now() + HINT_TIME;
    let mut out = Vec::new();
    let mut queue = std::collections::VecDeque::from([frame.clone()]);
    let mut read = 0;
    while let Some(node) = queue.pop_front() {
        if read >= HINT_BUDGET || Instant::now() >= deadline {
            return (out, false);
        }
        let kids = children(c, &node).await;
        let mut set = tokio::task::JoinSet::new();
        for (i, kid) in kids.iter().enumerate() {
            let (c, kid) = (c.clone(), kid.clone());
            set.spawn(async move {
                let states: Vec<u32> = call(&c, &kid.0, &kid.1, ACCESSIBLE, "GetState", &()).await.unwrap_or_default();
                let showing = states.first().is_some_and(|w| w & SHOWING != 0);
                if !showing {
                    return (i, None, false, None);
                }
                let r = extents(&c, &kid).await;
                let ifaces: Vec<String> = call(&c, &kid.0, &kid.1, ACCESSIBLE, "GetInterfaces", &()).await.unwrap_or_default();
                let click = ifaces.iter().any(|f| f == ACTION);
                let e = if click { elem(&c, &kid).await } else { None };
                (i, r, click, e)
            });
        }
        let mut info = Vec::new();
        while let Some(Ok(r)) = set.join_next().await {
            info.push(r);
        }
        info.sort_by_key(|(i, ..)| *i);
        for (i, r, click, e) in info {
            read += 1;
            // hidden (another tab, a closed menu) or off the window: nor its children
            let Some(r) = r.filter(|r| overlaps(*r, win)) else { continue };
            // a click target, not a whole panel that happens to have actions
            if click && (r.w < win.w || r.h < win.h) && (r.w as i64 * r.h as i64) * 4 < win.w as i64 * win.h as i64 {
                out.push((r, e));
            }
            queue.push_back(kids[i].clone());
        }
    }
    (out, true)
}

/// The panel's buttons showing in GNOME Shell's tree: its top bar menus and tray
/// icons (role menu, panel high). Read breadth first through what is showing.
async fn panel_buttons(c: &Connection, shell: &Node) -> Vec<(Rect, Option<Elem>)> {
    let deadline = Instant::now() + HINT_TIME / 2;
    let mut out = Vec::new();
    let mut queue = std::collections::VecDeque::from([shell.clone()]);
    let mut read = 0;
    while let Some(node) = queue.pop_front() {
        if read >= PANEL_BUDGET || Instant::now() >= deadline {
            break;
        }
        let kids = children(c, &node).await;
        let mut set = tokio::task::JoinSet::new();
        for (i, kid) in kids.iter().enumerate() {
            let (c, kid) = (c.clone(), kid.clone());
            set.spawn(async move {
                let states: Vec<u32> = call(&c, &kid.0, &kid.1, ACCESSIBLE, "GetState", &()).await.unwrap_or_default();
                if !states.first().is_some_and(|w| w & SHOWING != 0) {
                    return (i, false, None);
                }
                let role: Option<u32> = call(&c, &kid.0, &kid.1, ACCESSIBLE, "GetRole", &()).await;
                let mut button = None;
                if role == Some(ROLE_MENU) {
                    if let Some(r) = extents(&c, &kid).await.filter(|r| r.h <= PANEL_MAX_H) {
                        button = Some((r, elem(&c, &kid).await));
                    }
                }
                (i, true, button)
            });
        }
        let mut info = Vec::new();
        while let Some(Ok(r)) = set.join_next().await {
            info.push(r);
        }
        info.sort_by_key(|(i, ..)| *i);
        for (i, showing, button) in info {
            read += 1;
            match button {
                // a button: what is inside it is its icon and label, and its menu
                Some(b) => out.push(b),
                None if showing => queue.push_back(kids[i].clone()),
                None => {}
            }
        }
    }
    out
}

/// One of the shell's menu items is showing: read through what is showing, breadth
/// first, until one is found. A closed menu's items are not showing, nor read.
async fn menu_item_showing(c: &Connection, shell: &Node) -> bool {
    let mut queue = std::collections::VecDeque::from([shell.clone()]);
    let mut read = 0;
    while let Some(node) = queue.pop_front() {
        if read >= PANEL_BUDGET {
            return false;
        }
        let kids = children(c, &node).await;
        let mut set = tokio::task::JoinSet::new();
        for (i, kid) in kids.iter().enumerate() {
            let (c, kid) = (c.clone(), kid.clone());
            set.spawn(async move {
                let states: Vec<u32> = call(&c, &kid.0, &kid.1, ACCESSIBLE, "GetState", &()).await.unwrap_or_default();
                if !states.first().is_some_and(|w| w & SHOWING != 0) {
                    return (i, false, false);
                }
                let role: Option<u32> = call(&c, &kid.0, &kid.1, ACCESSIBLE, "GetRole", &()).await;
                (i, true, role == Some(ROLE_MENU_ITEM))
            });
        }
        let mut info = Vec::new();
        while let Some(Ok(r)) = set.join_next().await {
            info.push(r);
        }
        info.sort_by_key(|(i, ..)| *i);
        for (i, showing, item) in info {
            read += 1;
            if item {
                return true;
            }
            if showing {
                queue.push_back(kids[i].clone());
            }
        }
    }
    false
}
