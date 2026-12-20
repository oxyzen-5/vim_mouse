//! vim_mouse - control the mouse from the keyboard (Linux X11, Windows, macOS).
//!
//! Idle      every key reaches your apps as usual.
//!           tap Left Shift  -> grid mode
//!           tap Left Ctrl   -> free mode
//!           tap Right Shift -> grid on / off (from any mode)
//!
//! Grid      two letters pick a cell (row, column); the pointer jumps there.
//!           1-9 refine inside the cell (3x3 subgrid); more digits zoom into
//!           the picked box with a finer 3x3, down to a few pixels.
//!           Space click (press again quickly for double / triple click)
//!           Shift+Space right click
//!           Alt+Space start a drag: pick the drop point, Space drops it
//!           (tap Ctrl mid-drag to carry it into free mode and scroll)
//!           Backspace undo last key (one zoom level), tap Alt keep pointer
//!           here and close, tap Shift next monitor, tap Ctrl switch to free
//!           mode, Esc close and put the pointer back.
//!           Before a pick: . repeat the last action (3 . = three times),
//!           , the action before it, , , all of the last 5 numbered (digit runs one).
//!
//! Free      hold h j k l (or the arrow keys) to move (eased, continuous)
//!           digits then h j k l / arrows jump that many steps (5 l = 5 × 40 px right; a / a + w /
//!           s d f held scale the step like the speed)
//!           hold s / d / f to go faster (they stack), hold a to go slower (a + w: slower still)
//!           Space / r / e = left / right / middle button (hold to drag)
//!           m , . /  scroll up, down, left, right
//!           Esc or tap Ctrl -> idle, tap Shift -> grid
//!
//! Settings: `vim_mouse --settings`, or the YAML config file
//! (`vim_mouse --print-default-config` prints a starting file).
#![cfg_attr(windows, windows_subsystem = "windows")] // a tray app: no console window

mod app;
mod config;
mod controller;
mod demo;
mod grid;
mod hints;
mod hot;
mod keys;
mod platform;
mod reload;
mod render;
mod settings;
mod state;

use std::process::ExitCode;

const USAGE: &str = "usage: vim_mouse [--version] [--settings [TAB]] [--demo [LESSON]] [--print-default-config] [--config-path] [--preview DIR]";

fn main() -> ExitCode {
    // Windows: no console window of its own (it is a tray app); run from a terminal,
    // it borrows that terminal so --version, --help and errors still print there.
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--version") => {
            println!("vim_mouse {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Some("--print-default-config") => {
            print!("{}", config::Config::default().to_yaml());
            return ExitCode::SUCCESS;
        }
        Some("--settings") => {
            return match settings::run(args.get(1).map(String::as_str)) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("vim_mouse: {e}");
                    ExitCode::FAILURE
                }
            };
        }
        Some("--demo") => {
            return match demo::run(args.get(1).map(String::as_str)) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("vim_mouse: {e}");
                    ExitCode::FAILURE
                }
            };
        }
        Some("--config-path") => {
            println!("{}", config::config_path().display());
            return ExitCode::SUCCESS;
        }
        Some("--preview") => {
            let dir = args.get(1).map(String::as_str).unwrap_or(".");
            return match preview(dir) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("vim_mouse: {e}");
                    ExitCode::FAILURE
                }
            };
        }
        Some("-h" | "--help") => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Some(other) => {
            eprintln!("vim_mouse: unknown option {other}\n{USAGE}");
            return ExitCode::FAILURE;
        }
        None => {}
    }
    match app::run(config::Config::load()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("vim_mouse: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Write PNGs of every overlay state to `dir`, without opening any window.
fn preview(dir: &str) -> Result<(), String> {
    use controller::{Hud, Kind};
    use platform::Rect;
    let cfg = config::Config::load();
    let theme = render::Theme::new(&cfg);
    let text = render::Text::new();
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let save = |name: &str, pm: &tiny_skia::Pixmap| {
        let path = std::path::Path::new(dir).join(name);
        pm.save_png(&path).map_err(|e| format!("{}: {e}", path.display()))
    };
    let mut g = grid::Grid::new(&cfg);
    g.show_on(Rect::new(0, 0, 1280, 720));
    save("grid.png", &render::draw_grid(&g, &theme, &text, 1.0, (0, 0), 1.0))?;
    g.type_key('j');
    save("grid_row.png", &render::draw_grid(&g, &theme, &text, 1.0, (0, 0), 1.0))?;
    g.type_key('m');
    save("grid_cell.png", &render::draw_grid(&g, &theme, &text, 1.0, (0, 0), 1.0))?;
    g.select_sub(4);
    save("grid_zoom1.png", &render::draw_grid(&g, &theme, &text, 1.0, (0, 0), 1.0))?;
    g.select_sub(5);
    save("grid_zoom2.png", &render::draw_grid(&g, &theme, &text, 1.0, (0, 0), 1.0))?;
    let hud = Hud { label: "FREE · fast".into(), kind: Kind::Free, buttons: vec!["L".into()] };
    save("hud.png", &render::draw_hud(&hud, (false, false), &theme, &text, 1.0, 1.0))?;
    let toast = render::draw_toast("vim_mouse ready · tap Left Shift: grid", Kind::Info, &theme, &text, 1.0, 1.0);
    save("toast.png", &toast.0)?;
    save("help.png", &render::draw_help(&cfg, &theme, &text, 1.0, 1.0, true).0)?;
    save("ripple.png", &render::draw_ripple(theme.accent, 0.3, 1.0, 1.0))?;
    println!("wrote previews to {dir}");
    Ok(())
}
