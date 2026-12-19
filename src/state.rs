//! What vim_mouse remembers about itself between runs (not settings): whether the demo
//! has been shown, and the version that last ran.
//!
//! Kept next to the config file, in the user's config folder, never in the install
//! folder: upgrading or reinstalling vim_mouse keeps it, and the settings with it.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// The demo opened once on its own; later only from the tray.
    pub demo_shown: bool,
    /// Version that last ran.
    pub version: String,
}

pub fn state_path() -> PathBuf {
    config::config_path().with_file_name("state.yaml")
}

impl State {
    /// The saved state, or a fresh one (first launch) if there is none or it is unreadable.
    pub fn load_from(path: &Path) -> State {
        std::fs::read_to_string(path).ok().and_then(|t| serde_norway::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let tmp = path.with_extension("yaml.tmp");
        let text = serde_norway::to_string(self).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_bad_file_is_a_first_launch() {
        let dir = std::env::temp_dir().join(format!("vim_mouse_state_{}", std::process::id()));
        let path = dir.join("state.yaml");
        assert_eq!(State::load_from(&path), State::default());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, "demo_shown: [").unwrap();
        assert!(!State::load_from(&path).demo_shown);
        let s = State { demo_shown: true, version: "1.2.0".into() };
        s.save_to(&path).unwrap();
        assert_eq!(State::load_from(&path), s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lives_next_to_the_config() {
        assert_eq!(state_path().parent(), config::config_path().parent());
    }
}
