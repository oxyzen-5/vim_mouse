//! Live config reload: watch the config file and hand back a new config when it changes.
//!
//! Polls the file's size and modification time (no extra dependency, works the same
//! on every OS, and survives editors that save by writing a new file and renaming it).

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use crate::config::Config;

/// How often the file is looked at.
pub const POLL: Duration = Duration::from_millis(500);

/// What the file looked like last time: None when there is no file.
type Stamp = Option<(SystemTime, u64)>;

pub struct Watcher {
    path: PathBuf,
    stamp: Stamp,
    next: Instant,
}

/// A change seen on disk.
#[derive(Debug, PartialEq)]
pub enum Change {
    Loaded(Config),
    /// The file is there but unusable; the running config stays.
    Bad(String),
}

fn stamp(path: &PathBuf) -> Stamp {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len()))
}

impl Watcher {
    /// Starts from the file as it is now, so only later edits count.
    pub fn new(path: PathBuf, now: Instant) -> Watcher {
        let stamp = stamp(&path);
        Watcher { path, stamp, next: now + POLL }
    }

    /// Look at the file if it is time to; Some when it changed since last time.
    pub fn poll(&mut self, now: Instant) -> Option<Change> {
        if now < self.next {
            return None;
        }
        self.next = now + POLL;
        let s = stamp(&self.path);
        if s == self.stamp {
            return None;
        }
        self.stamp = s;
        Some(match Config::load_from(&self.path) {
            Ok(cfg) => Change::Loaded(cfg),
            Err(e) => Change::Bad(e),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_edits_bad_files_and_removal() {
        let dir = std::env::temp_dir().join(format!("vim_mouse_reload_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.yaml");
        let _ = std::fs::remove_file(&path);
        let t0 = Instant::now();
        let mut w = Watcher::new(path.clone(), t0);
        let mut t = t0;
        let mut tick = || {
            t += POLL;
            t
        };

        assert_eq!(w.poll(tick()), None); // nothing there, nothing changed
        std::fs::write(&path, "free:\n  slow_factor: 0.1\n").unwrap();
        match w.poll(tick()) {
            Some(Change::Loaded(c)) => assert_eq!(c.free.slow_factor, 0.1),
            other => panic!("expected a load, got {other:?}"),
        }
        assert_eq!(w.poll(tick()), None); // unchanged since

        std::fs::write(&path, "free: [broken\n").unwrap();
        assert!(matches!(w.poll(tick()), Some(Change::Bad(_))));

        std::fs::remove_file(&path).unwrap();
        assert_eq!(w.poll(tick()), Some(Change::Loaded(Config::default())));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn waits_between_looks() {
        let path = std::env::temp_dir().join("vim_mouse_reload_never_there.yaml");
        let t0 = Instant::now();
        let mut w = Watcher::new(path, t0);
        assert_eq!(w.poll(t0), None);
        assert_eq!(w.next, t0 + POLL);
    }
}
