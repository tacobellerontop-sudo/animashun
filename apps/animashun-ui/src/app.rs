use animashun_core::config::{AppAction, AppRule, BatteryAction, Corner, DisplayPauseMode};
use animashun_core::ipc::{self, MonitorStatus, Request, Response};
use animashun_core::manifest::WallpaperKind;
use animashun_core::{Config, Wallpaper};
use eframe::egui::{self, Color32, RichText};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::thumbs::Thumbnails;

const STATUS_REFRESH: Duration = Duration::from_secs(2);

fn config_path() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("animashun")
        .join("config.toml")
}

/// Package folders in `wallpapers/samples` next to the executables (or
/// above them, for a development build in `target/release`).
fn bundled_wallpapers() -> Vec<PathBuf> {
    let Some(exe) = std::env::current_exe().ok() else { return Vec::new() };
    let Some(dir) = exe.ancestors().skip(1).map(|a| a.join("wallpapers").join("samples")).find(|d| d.is_dir()) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.join("wallpaper.toml").is_file())
        .collect();
    // Visualisers first: they are what people look for.
    found.sort_by_key(|p| {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        (!VISUALISERS.contains(&name.as_str()), name)
    });
    found
}

const VISUALISERS: &[&str] = &["equalizer", "pulse", "aurora-bars"];

#[derive(Clone)]
struct Info {
    title: String,
    kind: Option<WallpaperKind>,
    description: Option<String>,
    credit: Option<String>,
    /// The file to take the thumbnail from.
    preview: PathBuf,
    ok: bool,
}

impl Info {
    fn kind_label(&self) -> &'static str {
        match self.kind {
            Some(WallpaperKind::Image) => "Picture",
            Some(WallpaperKind::AnimatedImage) => "Animated image",
            Some(WallpaperKind::Video) => "Video",
            Some(WallpaperKind::Shader) => "Shader",
            Some(WallpaperKind::Web) => "Web page",
            None => "Missing",
        }
    }
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Tab {
    Wallpapers,
    Performance,
    Pausing,
    Widgets,
}

pub struct Settings {
    path: PathBuf,
    saved: Config,
    config: Config,
    tab: Tab,
    monitors: Vec<MonitorStatus>,
    core_running: bool,
    last_status: Option<Instant>,
    message: Option<(String, bool)>,
    new_rule: String,
    new_rule_action: AppAction,
    selected: Option<usize>,
    /// The sample wallpapers shipped next to the app.
    bundled: Vec<PathBuf>,
    infos: HashMap<PathBuf, Info>,
    thumbs: Thumbnails,
}

impl Settings {
    pub fn load(ctx: &egui::Context) -> Self {
        let path = config_path();
        let (config, message) = match Config::load(&path) {
            Ok(c) => (c, None),
            Err(e) => (Config::default(), Some((format!("{e}. Showing defaults."), true))),
        };
        Self {
            path,
            saved: config.clone(),
            config,
            tab: Tab::Wallpapers,
            monitors: Vec::new(),
            core_running: false,
            last_status: None,
            message,
            new_rule: String::new(),
            new_rule_action: AppAction::Pause,
            selected: None,
            bundled: bundled_wallpapers(),
            infos: HashMap::new(),
            thumbs: Thumbnails::new(ctx),
        }
    }

    fn refresh_status(&mut self) {
        match ipc::request(&Request::Status) {
            Ok(Response::Status { monitors }) => {
                self.monitors = monitors;
                self.core_running = true;
            }
            _ => {
                self.monitors.clear();
                self.core_running = false;
            }
        }
        self.last_status = Some(Instant::now());
    }

    fn send(&mut self, req: Request) {
        self.message = Some(match ipc::request(&req) {
            Ok(Response::Error { message }) => (message, true),
            Ok(_) => ("Done.".into(), false),
            Err(_) => ("The background process isn't running. Start animashund.exe first.".into(), true),
        });
        self.refresh_status();
    }

    fn save(&mut self) {
        match self.config.save(&self.path) {
            Ok(()) => {
                self.saved = self.config.clone();
                if self.core_running {
                    self.send(Request::Reload);
                } else {
                    self.message = Some(("Saved. It applies when the background process starts.".into(), false));
                }
            }
            Err(e) => self.message = Some((e.to_string(), true)),
        }
    }

    fn add_to_library(&mut self, path: PathBuf) {
        match Wallpaper::load(&path) {
            Ok(_) if !self.config.library.items.contains(&path) => {
                self.config.library.items.push(path);
                self.selected = Some(self.bundled.len() + self.config.library.items.len() - 1);
            }
            Ok(_) => {}
            Err(e) => self.message = Some((e.to_string(), true)),
        }
    }

    fn set_wallpaper(&mut self, path: &Path, monitor: Option<String>) {
        // The core writes the assignment to config.toml itself.
        if self.config != self.saved {
            self.save();
        }
        self.send(Request::Set { path: path.to_owned(), monitor });
        if let Ok(c) = Config::load(&self.path) {
            self.config.wallpapers = c.wallpapers.clone();
            self.saved.wallpapers = c.wallpapers;
        }
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let (dot, text) = if self.core_running {
                (Color32::from_rgb(60, 180, 110), "Running")
            } else {
                (Color32::from_rgb(200, 80, 80), "Not running")
            };
            ui.label(RichText::new("●").color(dot));
            ui.label(text);
            ui.separator();
            let paused = self.monitors.iter().any(|m| m.reason == "UserPaused");
            ui.add_enabled_ui(self.core_running, |ui| {
                if paused {
                    if ui.button("Resume").clicked() {
                        self.send(Request::Resume);
                    }
                } else if ui.button("Pause").clicked() {
                    self.send(Request::Pause);
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let dirty = self.config != self.saved;
                if ui.add_enabled(dirty, egui::Button::new("Save")).clicked() {
                    self.save();
                }
                if ui.add_enabled(dirty, egui::Button::new("Discard")).clicked() {
                    self.config = self.saved.clone();
                }
            });
        });
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.tab, Tab::Wallpapers, "Wallpapers");
            ui.selectable_value(&mut self.tab, Tab::Performance, "Performance");
            ui.selectable_value(&mut self.tab, Tab::Pausing, "Pausing");
            ui.selectable_value(&mut self.tab, Tab::Widgets, "Widgets");
        });
        ui.separator();
    }

    fn wallpapers_tab(&mut self, ui: &mut egui::Ui) {
        ui.heading("Monitors");
        if self.monitors.is_empty() {
            ui.label("No monitors reported. Is the background process running?");
        }
        let monitors = self.monitors.clone();
        egui::Grid::new("monitors").striped(true).num_columns(3).show(ui, |ui| {
            for m in &monitors {
                match &m.wallpaper {
                    Some(p) => {
                        let info = self.info(p);
                        self.thumbnail(ui, &info, egui::vec2(96.0, 54.0));
                        ui.vertical(|ui| {
                            ui.label(RichText::new(&m.id).strong());
                            ui.label(&info.title);
                        });
                    }
                    None => {
                        ui.label("");
                        ui.vertical(|ui| {
                            ui.label(RichText::new(&m.id).strong());
                            ui.label(RichText::new("No wallpaper").weak());
                        });
                    }
                }
                ui.label(format!("{} ({})", m.playback, m.reason));
                ui.end_row();
            }
        });

        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.heading("Library");
            if ui.button("Add file…").clicked()
                && let Some(p) = rfd::FileDialog::new()
                    .add_filter(
                        "Wallpapers",
                        &[
                            "png", "jpg", "jpeg", "bmp", "webp", "gif", "apng", "mp4", "m4v", "mov", "webm", "mkv",
                            "wmv", "avi", "glsl", "frag", "wgsl", "hlsl",
                        ],
                    )
                    .pick_file()
            {
                self.add_to_library(p);
            }
            if ui.button("Add package folder…").clicked()
                && let Some(p) = rfd::FileDialog::new().pick_folder()
            {
                self.add_to_library(p);
            }
        });

        let monitors: Vec<String> = self.monitors.iter().map(|m| m.id.clone()).collect();
        let mut action: Option<(PathBuf, Option<String>)> = None;
        let mut remove: Option<usize> = None;
        // Built-in samples come first and can't be removed.
        let builtin = self.bundled.len();
        let items: Vec<PathBuf> = self.bundled.iter().chain(&self.config.library.items).cloned().collect();
        if self.selected.is_some_and(|i| i >= items.len()) {
            self.selected = None;
        }

        // The selected wallpaper, larger, with its details and actions.
        if let Some(i) = self.selected {
            let path = &items[i];
            let info = self.info(path);
            ui.add_space(6.0);
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    self.thumbnail(ui, &info, egui::vec2(320.0, 180.0));
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&info.title).heading());
                        ui.label(RichText::new(info.kind_label()).weak());
                        if let Some(d) = &info.description {
                            ui.label(d);
                        }
                        if let Some(a) = &info.credit {
                            ui.label(RichText::new(a).weak().small());
                        }
                        ui.label(RichText::new(path.display().to_string()).weak().small());
                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            if ui.add_enabled(info.ok, egui::Button::new("Set on all monitors")).clicked() {
                                action = Some((path.clone(), None));
                            }
                            if monitors.len() > 1 {
                                for m in &monitors {
                                    if ui.add_enabled(info.ok, egui::Button::new(format!("Set on {m}"))).clicked() {
                                        action = Some((path.clone(), Some(m.clone())));
                                    }
                                }
                            }
                            if i >= builtin && ui.button("Remove from library").clicked() {
                                remove = Some(i - builtin);
                            }
                        });
                    });
                });
            });
        }

        // Every wallpaper in the library as a card; click one to select it.
        ui.add_space(6.0);
        let card = egui::vec2(160.0, 90.0);
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (i, path) in items.iter().enumerate() {
                    let info = self.info(path);
                    let selected = self.selected == Some(i);
                    let response = ui
                        .vertical(|ui| {
                            ui.set_width(card.x);
                            self.thumbnail(ui, &info, card);
                            ui.add(egui::Label::new(RichText::new(&info.title).strong()).truncate());
                            let kind = if i < builtin {
                                format!("{} · built-in", info.kind_label())
                            } else {
                                info.kind_label().to_owned()
                            };
                            ui.label(RichText::new(kind).weak().small());
                        })
                        .response
                        .interact(egui::Sense::click());
                    if selected {
                        ui.painter().rect_stroke(
                            response.rect.expand(3.0),
                            4.0,
                            ui.visuals().selection.stroke,
                            egui::StrokeKind::Outside,
                        );
                    }
                    if response.clicked() {
                        self.selected = Some(i);
                    }
                    if response.double_clicked() && info.ok {
                        action = Some((path.clone(), None));
                    }
                }
            });
            if items.is_empty() {
                ui.label(
                    RichText::new("Your library is empty. Add a picture, video, GIF or shader, or a package folder.")
                        .weak(),
                );
            }
        });
        if let Some(i) = remove {
            self.config.library.items.remove(i);
            self.selected = None;
        }
        if let Some((path, monitor)) = action {
            self.set_wallpaper(&path, monitor);
        }
    }

    /// Title, kind and preview source for a library entry, cached.
    fn info(&mut self, path: &Path) -> Info {
        if let Some(i) = self.infos.get(path) {
            return i.clone();
        }
        let info = match Wallpaper::load(path) {
            Ok(w) => {
                let m = &w.manifest;
                let credit = match (&m.author, &m.license) {
                    (Some(a), Some(l)) => Some(format!("By {a}, {l}")),
                    (Some(a), None) => Some(format!("By {a}")),
                    (None, Some(l)) => Some(l.clone()),
                    (None, None) => None,
                };
                Info {
                    title: m.title.clone(),
                    kind: Some(w.kind()),
                    description: m.description.clone(),
                    credit,
                    preview: w.preview_path().unwrap_or_else(|| w.entry_path()),
                    ok: true,
                }
            }
            Err(e) => Info {
                title: path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into()),
                kind: None,
                description: Some(e.to_string()),
                credit: None,
                preview: path.to_owned(),
                ok: false,
            },
        };
        self.infos.insert(path.to_owned(), info.clone());
        info
    }

    fn thumbnail(&mut self, ui: &mut egui::Ui, info: &Info, size: egui::Vec2) {
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4.0, Color32::from_gray(24));
        // Shaders have no shell thumbnail unless the package has a preview.
        // Shader sources have no shell thumbnail; packages can add a preview.
        let is_source = info.preview.extension().and_then(|e| WallpaperKind::from_extension(&e.to_string_lossy()))
            == Some(WallpaperKind::Shader);
        let texture = if is_source { None } else { self.thumbs.get(ui.ctx(), &info.preview).cloned() };
        match texture {
            Some(t) => {
                // Cover-fit: fill the card, cropping the long side.
                let [w, h] = t.resolution().map(|v| v as f32);
                let (sx, sy) = (rect.width() / w, rect.height() / h);
                let scale = sx.max(sy);
                let (uw, uh) = (rect.width() / (w * scale), rect.height() / (h * scale));
                let uv = egui::Rect::from_center_size(egui::pos2(0.5, 0.5), egui::vec2(uw, uh));
                painter.image(t.id(), rect, uv, Color32::WHITE);
            }
            None => {
                let text = if self.thumbs.is_loading(&info.preview) { "…" } else { info.kind_label() };
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    text,
                    egui::FontId::proportional(14.0),
                    ui.visuals().weak_text_color(),
                );
            }
        }
    }

    fn performance_tab(&mut self, ui: &mut egui::Ui) {
        let p = &mut self.config.playback;
        ui.add(egui::Slider::new(&mut p.fps_cap, 5..=144).text("Frame rate limit (fps)"));
        ui.label(
            RichText::new(
                "Videos and animations never present more often than this. 30 is smooth for most wallpapers.",
            )
            .weak(),
        );
        ui.add_space(8.0);
        ui.add(egui::Slider::new(&mut p.render_scale, 0.25..=1.0).text("Shader render scale"));
        ui.label(
            RichText::new(
                "Shaders render at this fraction of the screen size and are scaled up. 0.5 does a quarter of the work.",
            )
            .weak(),
        );
        ui.add_space(8.0);
        ui.add(egui::Slider::new(&mut p.deep_sleep_after_secs, 5..=600).text("Deep sleep after (seconds paused)"));
        ui.label(RichText::new("After this long paused, decoders and GPU memory are released.").weak());
        ui.add_space(8.0);
        ui.add(egui::Slider::new(&mut p.debounce_ms, 50..=1000).text("Reaction delay (ms)"));
    }

    fn widgets_tab(&mut self, ui: &mut egui::Ui) {
        let c = &mut self.config.widgets.clock;
        ui.heading("Clock and date");
        ui.checkbox(&mut c.enabled, "Show a clock on the wallpaper");
        ui.add_enabled_ui(c.enabled, |ui| {
            ui.checkbox(&mut c.hour_24, "24-hour time");
            ui.checkbox(&mut c.show_date, "Show the date under the time");
            ui.horizontal(|ui| {
                ui.label("Position:");
                for (corner, label) in [
                    (Corner::TopLeft, "top left"),
                    (Corner::TopRight, "top right"),
                    (Corner::BottomLeft, "bottom left"),
                    (Corner::BottomRight, "bottom right"),
                    (Corner::Center, "center"),
                ] {
                    ui.radio_value(&mut c.position, corner, label);
                }
            });
            ui.add(egui::Slider::new(&mut c.scale, 0.5..=2.0).text("Size"));
            ui.add(egui::Slider::new(&mut c.opacity, 0.2..=1.0).text("Opacity"));
        });
        ui.label(
            RichText::new("The clock is redrawn once a minute and not at all while the wallpaper is paused.").weak(),
        );
    }

    fn pausing_tab(&mut self, ui: &mut egui::Ui) {
        let p = &mut self.config.pause;
        ui.checkbox(&mut p.pause_on_fullscreen, "Pause when a fullscreen app or game is running");
        ui.checkbox(&mut p.pause_when_covered, "Pause a monitor when windows cover it");
        ui.add_enabled(
            p.pause_when_covered,
            egui::Slider::new(&mut p.covered_threshold, 0.5..=1.0).text("Covered when this much is hidden"),
        );
        ui.horizontal(|ui| {
            ui.label("When one monitor is covered:");
            ui.radio_value(&mut p.display_mode, DisplayPauseMode::PerDisplay, "pause only that monitor");
            ui.radio_value(&mut p.display_mode, DisplayPauseMode::All, "pause all monitors");
        });
        ui.horizontal(|ui| {
            ui.label("On battery:");
            ui.radio_value(&mut p.on_battery, BatteryAction::Ignore, "keep going");
            ui.radio_value(&mut p.on_battery, BatteryAction::HalveFps, "halve the frame rate");
            ui.radio_value(&mut p.on_battery, BatteryAction::Pause, "pause");
        });
        ui.checkbox(&mut p.pause_on_battery_saver, "Pause when battery saver is on");
        ui.checkbox(&mut p.pause_on_remote_session, "Pause during remote desktop sessions");

        ui.add_space(12.0);
        ui.heading("App rules");
        ui.label(RichText::new("Decide what happens while a specific app is in front, by its .exe name.").weak());
        let mut remove = None;
        egui::Grid::new("rules").striped(true).num_columns(3).show(ui, |ui| {
            for (i, r) in p.app_rules.iter_mut().enumerate() {
                ui.label(&r.process);
                ui.horizontal(|ui| {
                    ui.radio_value(&mut r.action, AppAction::Pause, "pause");
                    ui.radio_value(&mut r.action, AppAction::KeepPlaying, "keep playing");
                });
                if ui.button("Remove").clicked() {
                    remove = Some(i);
                }
                ui.end_row();
            }
        });
        if let Some(i) = remove {
            p.app_rules.remove(i);
        }
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.new_rule).hint_text("game.exe").desired_width(160.0));
            ui.radio_value(&mut self.new_rule_action, AppAction::Pause, "pause");
            ui.radio_value(&mut self.new_rule_action, AppAction::KeepPlaying, "keep playing");
            let name = self.new_rule.trim().to_owned();
            if ui.add_enabled(!name.is_empty(), egui::Button::new("Add rule")).clicked() {
                p.app_rules.retain(|r| !r.process.eq_ignore_ascii_case(&name));
                p.app_rules.push(AppRule { process: name, action: self.new_rule_action });
                self.new_rule.clear();
            }
        });
    }
}

impl eframe::App for Settings {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // Refresh the status only while the window is open, every 2 s.
        if self.last_status.is_none_or(|t| t.elapsed() >= STATUS_REFRESH) {
            self.refresh_status();
        }
        ui.ctx().request_repaint_after(STATUS_REFRESH);

        egui::Frame::central_panel(ui.style()).show(ui, |ui| {
            self.header(ui);
            match self.tab {
                Tab::Wallpapers => self.wallpapers_tab(ui),
                Tab::Performance => self.performance_tab(ui),
                Tab::Pausing => self.pausing_tab(ui),
                Tab::Widgets => self.widgets_tab(ui),
            }
            if let Some((msg, is_error)) = &self.message {
                ui.add_space(8.0);
                let color = if *is_error { Color32::from_rgb(220, 90, 90) } else { ui.visuals().weak_text_color() };
                ui.label(RichText::new(msg).color(color));
            }
        });
    }
}
