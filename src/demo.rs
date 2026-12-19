//! The demo (`vim_mouse --demo`, the tray's "Demo…", and on first launch): short
//! hands-on lessons, each with a target that only reacts to the real thing (a click,
//! a double click, a right click, a drag, a scroll), done with vim_mouse's keys.
//!
//! Instructions use the keys from the user's config, so a remapped key shows as mapped.

use eframe::egui::{self, vec2, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};

use crate::config::Config;
use crate::keys::{norm, pretty};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Task {
    Click,
    Fine,
    Double,
    Right,
    Drag,
    Free,
    Scroll,
    Repeat,
    Help,
}

struct Lesson {
    title: &'static str,
    steps: Vec<String>,
    task: Task,
}

/// Marks around a key name in a step; drawn as a key cap.
const KEY_OPEN: char = '\u{1}';
const KEY_CLOSE: char = '\u{2}';

/// A key as the help sheet shows it, marked to be drawn as a key cap.
fn k(name: &str) -> String {
    format!("{KEY_OPEN}{}{KEY_CLOSE}", pretty(&norm(name)))
}

/// A step's text split into (text, is_key) parts.
fn parts(step: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    for (i, chunk) in step.split(KEY_OPEN).enumerate() {
        match chunk.split_once(KEY_CLOSE) {
            Some((key, rest)) if i > 0 => {
                out.push((key.to_string(), true));
                if !rest.is_empty() {
                    out.push((rest.to_string(), false));
                }
            }
            _ if !chunk.is_empty() => out.push((chunk.to_string(), false)),
            _ => {}
        }
    }
    out
}

/// One numbered step, keys drawn as caps.
fn step(ui: &mut egui::Ui, n: usize, text: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.label(RichText::new(format!("{n}.  ")).size(15.0));
        for (t, key) in parts(text) {
            if key {
                ui.label(RichText::new(format!(" {t} ")).size(15.0).strong().color(Color32::BLACK).background_color(YELLOW));
            } else {
                ui.label(RichText::new(t).size(15.0));
            }
        }
    });
}

fn lessons(cfg: &Config) -> Vec<Lesson> {
    let (hk, g, f) = (&cfg.hotkeys, &cfg.grid, &cfg.free);
    let open = format!("Tap {} on its own to open the grid.", k(&hk.grid));
    vec![
        Lesson {
            title: "Jump and click",
            steps: vec![
                open.clone(),
                "Type the two letters of the cell over the green button: row, then column.".into(),
                format!("Press {} to click it.", k(&g.click)),
            ],
            task: Task::Click,
        },
        Lesson {
            title: "Aim finer with the 3x3",
            steps: vec![
                format!("{open} Pick the cell over the small dot."),
                format!(
                    "A 3x3 panel opens. Type the key ({} …) of the box nearest the dot; another key zooms in further.",
                    g.subgrid_keys.chars().take(3).map(String::from).collect::<Vec<_>>().join(" ")
                ),
                format!("{} undoes one key. {} clicks.", k(&g.undo), k(&g.click)),
            ],
            task: Task::Fine,
        },
        Lesson {
            title: "Double click",
            steps: vec![
                format!("{open} Pick the tile."),
                format!("Press {} twice, quickly.", k(&g.click)),
            ],
            task: Task::Double,
        },
        Lesson {
            title: "Right click",
            steps: vec![
                format!("{open} Pick the tile."),
                format!("Hold {} and press {}.", k(&g.right_click_modifier), k(&g.click)),
            ],
            task: Task::Right,
        },
        Lesson {
            title: "Drag",
            steps: vec![
                format!("{open} Pick the orange chip."),
                format!("Hold {} and press {}: the drag starts.", k(&g.drag_modifier), k(&g.click)),
                format!("Type the letters of a cell inside the box, then {} drops the chip there.", k(&g.click)),
            ],
            task: Task::Drag,
        },
        Lesson {
            title: "Free mode",
            steps: vec![
                format!("Tap {} on its own: the pointer now moves with keys.", k(&hk.free)),
                format!(
                    "Hold {} {} {} {} to move. Hold {} to go faster, {} to go slower and finer, {} with it for finer still.",
                    k(&f.left),
                    k(&f.down),
                    k(&f.up),
                    k(&f.right),
                    f.boost.iter().map(|b| k(b)).collect::<Vec<_>>().join(" / "),
                    k(&f.slow),
                    k(&f.slower)
                ),
                format!("{} clicks the small target. {} or tapping {} again ends free mode.", k(&f.click_left), k(&f.exit), k(&hk.free)),
            ],
            task: Task::Free,
        },
        Lesson {
            title: "Scroll",
            steps: vec![
                format!("In free mode, put the pointer over the list."),
                format!(
                    "{} scrolls down and {} scrolls up ({} and {} scroll sideways). Scroll to row 60.",
                    k(&f.scroll_down),
                    k(&f.scroll_up),
                    k(&f.scroll_left),
                    k(&f.scroll_right)
                ),
            ],
            task: Task::Scroll,
        },
        Lesson {
            title: "Repeat with a count",
            steps: vec![
                "Click the +1 button once with the grid.".into(),
                format!(
                    "{open} Before typing any letter, type {} then {}, and the same click runs four more times.",
                    k("4"),
                    k(&g.repeat)
                ),
                format!("{} alone repeats the last grid action once: a click, double click, right click, drag or move.", k(&g.repeat)),
                format!(
                    "{} picks the action before that one ({} runs it); {} again shows the last {}, numbered on the grid: type a number to run one.",
                    k(&g.history),
                    k(&g.repeat),
                    k(&g.history),
                    g.history_size
                ),
            ],
            task: Task::Repeat,
        },
        Lesson {
            title: "Every key in one place",
            steps: vec![
                format!("In grid or free mode, press {} for a sheet of every key, including any you changed.", k(&hk.help)),
                format!("{} or {} closes it.", k(&hk.help), k(&g.cancel)),
                format!(
                    "{} in the grid closes it and puts the pointer back. Tap {} on its own to close the grid from any mode.",
                    k(&g.cancel),
                    if hk.grid_toggle.trim().is_empty() { k(&hk.grid) } else { k(&hk.grid_toggle) }
                ),
                "Tray menu: Settings… changes any key or speed, and Demo… brings these lessons back.".into(),
            ],
            task: Task::Help,
        },
    ]
}

struct App {
    lessons: Vec<Lesson>,
    at: usize,
    done: Vec<bool>,
    /// Drag lesson: the chip's top-left, relative to the practice area.
    chip: Vec2,
    counter: u32,
}

/// `start`: the lesson to open on, counted from 1.
pub fn run(start: Option<&str>) -> Result<(), String> {
    let cfg = Config::load();
    let lessons = lessons(&cfg);
    let n = lessons.len();
    let at = match start {
        None => 0,
        Some(s) => match s.parse::<usize>() {
            Ok(i) if (1..=n).contains(&i) => i - 1,
            _ => return Err(format!("demo lessons are 1 to {n}, not {s}")),
        },
    };
    let app = App { lessons, at, done: vec![false; n], chip: vec2(60.0, 140.0), counter: 0 };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("vim_mouse demo")
            .with_app_id("vim_mouse_demo")
            .with_active(true)
            .with_inner_size([760.0, 640.0])
            .with_min_inner_size([620.0, 560.0]),
        ..Default::default()
    };
    eframe::run_native("vim_mouse demo", options, Box::new(|_cc| Ok(Box::new(app)))).map_err(|e| e.to_string())
}

const GREEN: Color32 = Color32::from_rgb(0, 200, 120);
const ORANGE: Color32 = Color32::from_rgb(255, 140, 0);
const YELLOW: Color32 = Color32::from_rgb(255, 212, 0);
const PANEL: Color32 = Color32::from_rgb(38, 40, 46);

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let n = self.lessons.len();
        let task = self.lessons[self.at].task;
        if task == Task::Help {
            self.done[self.at] = true; // nothing to check: reading is the lesson
        }

        egui::Panel::bottom("nav").show(ui, |ui| {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(self.at > 0, egui::Button::new("‹ Back")).clicked() {
                    self.at -= 1;
                }
                let last = self.at + 1 == n;
                let label = match (last, self.done[self.at]) {
                    (true, _) => "Finish",
                    (false, true) => "Next ›",
                    (false, false) => "Skip ›",
                };
                if ui.add(egui::Button::new(RichText::new(label).strong()).min_size(vec2(90.0, 28.0))).clicked() {
                    if last {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    } else {
                        self.at += 1;
                    }
                }
                ui.add_space(12.0);
                for (i, d) in self.done.iter().enumerate() {
                    let c = if i == self.at { YELLOW } else if *d { GREEN } else { Color32::from_gray(90) };
                    let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 5.0, c);
                }
            });
            ui.add_space(8.0);
        });

        egui::CentralPanel::default().show(ui, |ui| {
            let lesson = &self.lessons[self.at];
            ui.weak(format!("Lesson {} of {}", self.at + 1, n));
            ui.heading(RichText::new(lesson.title).size(24.0).strong());
            ui.add_space(6.0);
            for (i, s) in lesson.steps.iter().enumerate() {
                step(ui, i + 1, s);
            }
            ui.add_space(10.0);
            if self.done[self.at] && task != Task::Help {
                ui.label(RichText::new("Done! Press Next when you're ready.").color(GREEN).strong().size(15.0));
            } else {
                ui.label(RichText::new(" ").size(15.0));
            }
            ui.add_space(6.0);
            let ok = self.practice(ui, task);
            if ok {
                self.done[self.at] = true;
            }
        });
    }
}

impl App {
    /// The lesson's practice area; true once the task has been done.
    fn practice(&mut self, ui: &mut egui::Ui, task: Task) -> bool {
        match task {
            Task::Scroll => return scroll_list(ui),
            Task::Repeat => {
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new(RichText::new("+1").size(22.0)).min_size(vec2(110.0, 56.0))).clicked() {
                        self.counter += 1;
                    }
                    ui.add_space(16.0);
                    ui.label(RichText::new(format!("clicked {} / 5", self.counter.min(5))).size(18.0));
                });
                return self.counter >= 5;
            }
            Task::Help => return true,
            _ => {}
        }
        let size = vec2(ui.available_width(), (ui.available_height() - 4.0).max(200.0));
        let (area, _) = ui.allocate_exact_size(size, Sense::hover());
        let p = ui.painter_at(area);
        p.rect_filled(area, 10.0, PANEL);
        let at = |fx: f32, fy: f32| area.min + vec2(area.width() * fx, area.height() * fy);
        let id = ui.scope_id().with(("target", task as u8));
        match task {
            Task::Click => {
                let r = Rect::from_center_size(at(0.66, 0.6), vec2(140.0, 48.0));
                let resp = ui.interact(r, id, Sense::click());
                p.rect_filled(r, 8.0, if resp.hovered() { GREEN.gamma_multiply(1.2) } else { GREEN });
                p.text(r.center(), Align2::CENTER_CENTER, "Click me", FontId::proportional(18.0), Color32::BLACK);
                resp.clicked()
            }
            Task::Fine => {
                let c = at(0.31, 0.43);
                let resp = ui.interact(Rect::from_center_size(c, vec2(12.0, 12.0)), id, Sense::click());
                p.circle_filled(c, 6.0, if resp.hovered() { YELLOW } else { GREEN });
                p.circle_stroke(c, 14.0, Stroke::new(1.0, Color32::from_gray(110)));
                resp.clicked()
            }
            Task::Double => tile(ui, &p, id, at(0.6, 0.5), "Double-click me", |r| r.double_clicked()),
            Task::Right => tile(ui, &p, id, at(0.4, 0.55), "Right-click me", |r| r.secondary_clicked()),
            Task::Drag => {
                let target = Rect::from_min_max(at(0.62, 0.18), at(0.94, 0.82));
                p.rect_stroke(target, 10.0, Stroke::new(2.0, GREEN), StrokeKind::Inside);
                p.text(target.center_top() + vec2(0.0, 16.0), Align2::CENTER_CENTER, "drop here", FontId::proportional(14.0), GREEN);
                let chip = Rect::from_min_size(area.min + self.chip, vec2(110.0, 40.0));
                let resp = ui.interact(chip, id, Sense::drag());
                if resp.dragged() {
                    let max = area.size() - chip.size();
                    self.chip = (self.chip + resp.drag_delta()).clamp(Vec2::ZERO, max);
                }
                let chip = Rect::from_min_size(area.min + self.chip, chip.size());
                p.rect_filled(chip, 8.0, ORANGE);
                p.text(chip.center(), Align2::CENTER_CENTER, "drag me", FontId::proportional(16.0), Color32::BLACK);
                // dropped (not still held) inside the box
                !resp.dragged() && target.contains(chip.center())
            }
            Task::Free => {
                let c = at(0.86, 0.22);
                let resp = ui.interact(Rect::from_center_size(c, vec2(18.0, 18.0)), id, Sense::click());
                p.circle_filled(c, 9.0, if resp.hovered() { YELLOW } else { GREEN });
                p.circle_stroke(c, 18.0, Stroke::new(1.0, Color32::from_gray(110)));
                let from: Pos2 = at(0.12, 0.8);
                p.text(from, Align2::CENTER_CENTER, "start here", FontId::proportional(13.0), Color32::from_gray(150));
                resp.clicked()
            }
            Task::Scroll | Task::Repeat | Task::Help => false,
        }
    }
}

fn tile(ui: &mut egui::Ui, p: &egui::Painter, id: egui::Id, c: Pos2, text: &str, hit: impl Fn(&egui::Response) -> bool) -> bool {
    let r = Rect::from_center_size(c, vec2(170.0, 90.0));
    let resp = ui.interact(r, id, Sense::click());
    p.rect_filled(r, 10.0, if resp.hovered() { GREEN.gamma_multiply(1.2) } else { GREEN });
    p.text(r.center(), Align2::CENTER_CENTER, text, FontId::proportional(17.0), Color32::BLACK);
    hit(&resp)
}

/// 60 rows; true once the last one is in view.
fn scroll_list(ui: &mut egui::Ui) -> bool {
    let out = egui::Frame::new().fill(PANEL).corner_radius(10.0).inner_margin(12.0).show(ui, |ui| {
        egui::ScrollArea::vertical().max_height((ui.available_height() - 30.0).max(160.0)).auto_shrink([false, false]).show(ui, |ui| {
            for i in 1..=60 {
                let text = RichText::new(format!("row {i}")).size(16.0);
                ui.label(if i == 60 { text.color(GREEN).strong() } else { text });
            }
        })
    });
    let s = out.inner;
    s.state.clamped_offset().y + s.inner_rect.height() >= s.content_size.y - 4.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_lesson_has_steps_and_tasks_are_unique() {
        let ls = lessons(&Config::default());
        assert_eq!(ls.len(), 9);
        let mut tasks: Vec<Task> = ls.iter().map(|l| l.task).collect();
        tasks.dedup();
        assert_eq!(tasks.len(), ls.len());
        assert!(ls.iter().all(|l| !l.steps.is_empty()));
    }

    #[test]
    fn steps_use_the_users_keys() {
        let mut cfg = Config::default();
        cfg.grid.click = "enter".into();
        cfg.hotkeys.free = "ctrl_r".into();
        cfg.grid.repeat = ",".into();
        let text: String = lessons(&cfg)
            .iter()
            .flat_map(|l| l.steps.clone())
            .collect::<Vec<_>>()
            .join("\n")
            .replace([KEY_OPEN, KEY_CLOSE], "");
        assert!(text.contains("Press Enter to click it."));
        assert!(text.contains("Tap Right Ctrl on its own"));
        assert!(text.contains("type 4 then ,, and"));
        assert!(!text.contains("Space to click"));
    }

    #[test]
    fn keys_split_out_of_steps() {
        let s = format!("Press {} then {}.", k("space"), k("."));
        assert_eq!(
            parts(&s),
            vec![
                ("Press ".to_string(), false),
                ("Space".to_string(), true),
                (" then ".to_string(), false),
                (".".to_string(), true),
                (".".to_string(), false)
            ]
        );
    }
}
