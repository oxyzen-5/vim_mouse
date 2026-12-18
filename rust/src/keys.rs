//! Key ids: the same names the Python vim_mouse uses in its config.
//!
//! A key id is a short lowercase string: a character for printable keys
//! ("a", ",", "/", "?" when Shift is down) or a name for the others
//! ("space", "esc", "backspace", "shift", "shift_r", "ctrl", "ctrl_r", "alt",
//! "alt_r", "alt_gr", "cmd", "cmd_r", "enter", "tab", "left", "f1", ...).
//! Left-hand modifiers have the bare name; right-hand ones end in `_r`.

/// Config key name -> the id the platform layer reports for that key.
pub fn norm(name: &str) -> String {
    let name = name.trim();
    if name.chars().count() == 1 {
        return name.to_lowercase();
    }
    let lower = name.to_lowercase();
    let id = match lower.as_str() {
        "shift_l" | "lshift" => "shift",
        "rshift" => "shift_r",
        "ctrl_l" | "control" | "control_l" | "lctrl" => "ctrl",
        "control_r" | "rctrl" => "ctrl_r",
        "alt_l" | "option" | "lalt" => "alt",
        "option_r" | "ralt" => "alt_r",
        "cmd_l" | "super" | "super_l" | "win" | "meta" | "command" => "cmd",
        "super_r" | "win_r" | "meta_r" | "command_r" => "cmd_r",
        "escape" => "esc",
        "return" => "enter",
        "bksp" => "backspace",
        "del" => "delete",
        other => other,
    };
    id.to_string()
}

/// Modifier groups: a config name like "shift" matches either Shift key while held.
pub fn modifier_group(name: &str) -> &'static [&'static str] {
    match name {
        "shift" => &["shift", "shift_r"],
        "ctrl" => &["ctrl", "ctrl_r"],
        "alt" => &["alt", "alt_r", "alt_gr"],
        "cmd" => &["cmd", "cmd_r"],
        _ => &[],
    }
}

/// How a key is shown in the help sheet.
pub fn pretty(name: &str) -> String {
    match name.to_lowercase().as_str() {
        "space" => "Space".into(),
        "esc" => "Esc".into(),
        "backspace" => "Backspace".into(),
        "shift" => "Shift".into(),
        "shift_r" => "Right Shift".into(),
        "ctrl" => "Ctrl".into(),
        "ctrl_r" => "Right Ctrl".into(),
        "alt" => if cfg!(target_os = "macos") { "Option".into() } else { "Alt".into() },
        "alt_r" => if cfg!(target_os = "macos") { "Right Option".into() } else { "Right Alt".into() },
        "cmd" => if cfg!(target_os = "macos") { "Cmd".into() } else { "Super".into() },
        "enter" => "Enter".into(),
        "tab" => "Tab".into(),
        _ => name.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_normalise_like_the_python_version() {
        assert_eq!(norm("A"), "a");
        assert_eq!(norm("Shift_L"), "shift");
        assert_eq!(norm("shift_r"), "shift_r");
        assert_eq!(norm("Escape"), "esc");
        assert_eq!(norm("?"), "?");
        assert_eq!(norm("space"), "space");
    }

    #[test]
    fn groups_cover_both_hands() {
        assert!(modifier_group("shift").contains(&"shift_r"));
        assert!(modifier_group("alt").contains(&"alt_gr"));
        assert!(modifier_group("x").is_empty());
    }
}
