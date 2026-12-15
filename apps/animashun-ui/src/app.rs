use animashun_core::config::{
    AppAction, AppRule, BatteryAction, Corner, DisplayPauseMode, Edge, VisualiserConfig, VisualiserStyle,
};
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
    /// Installed fonts, listed the first time the Widgets tab opens.
    fonts: Option<Vec<String>>,
    font_filter: String,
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
            fonts: None,
            font_filter: String::new(),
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
                            ui.add(egui::Label::new(RichText::new(&m.id).strong()).extend());
                            ui.label(&info.title);
                        });
                    }
                    None => {
                        ui.label("");
                        ui.vertical(|ui| {
                            ui.add(egui::Label::new(RichText::new(&m.id).strong()).extend());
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
        // Lay the cards out in as many columns as fit, then wrap onto new
        // rows; the whole tab scrolls vertically.
        let gap = ui.spacing().item_spacing.x + 8.0;
        let columns = (((ui.available_width() + gap) / (card.x + gap)).floor() as usize).max(1);
        {
            for (row, chunk) in items.chunks(columns).enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (col, path) in chunk.iter().enumerate() {
                        let i = row * columns + col;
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
                ui.add_space(6.0);
            }
            if items.is_empty() {
                ui.label(
                    RichText::new("Your library is empty. Add a picture, video, GIF or shader, or a package folder.")
                        .weak(),
                );
            }
        }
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
        if self.fonts.is_none() {
            self.fonts = Some(crate::fonts::installed());
        }
        let fonts = self.fonts.as_deref().unwrap_or_default();
        let c = &mut self.config.widgets.clock;
        ui.heading("Clock and date");
        ui.checkbox(&mut c.enabled, "Show a clock on the wallpaper");
        ui.add_enabled_ui(c.enabled, |ui| {
            egui::Grid::new("clock").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                ui.label("Format");
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut c.hour_24, "24-hour time");
                    ui.checkbox(&mut c.show_date, "show the date");
                });
                ui.end_row();
                ui.label("Position");
                ui.horizontal_wrapped(|ui| {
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
                ui.end_row();
                ui.label("Font");
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("clock-font")
                        .selected_text(c.font.as_str())
                        .width(220.0)
                        .height(320.0)
                        .show_ui(ui, |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.font_filter)
                                    .hint_text("Search fonts")
                                    .desired_width(200.0),
                            );
                            let filter = self.font_filter.to_lowercase();
                            for name in fonts.iter().filter(|n| n.to_lowercase().contains(&filter)) {
                                ui.selectable_value(&mut c.font, name.clone(), name);
                            }
                        });
                    ui.checkbox(&mut c.italic, "italic");
                });
                ui.end_row();
                ui.label("Weight");
                let names = |w: f64, _| {
                    match w as u16 {
                        ..=150 => "thin",
                        151..=250 => "extra light",
                        251..=350 => "light",
                        351..=450 => "regular",
                        451..=550 => "medium",
                        551..=650 => "semibold",
                        651..=750 => "bold",
                        751..=850 => "extra bold",
                        _ => "black",
                    }
                    .to_owned()
                };
                ui.add(egui::Slider::new(&mut c.weight, 100..=900).step_by(100.0).custom_formatter(names));
                ui.end_row();
                ui.label("Colour");
                ui.horizontal(|ui| {
                    ui.color_edit_button_srgb(&mut c.color);
                    if ui.small_button("white").clicked() {
                        c.color = [255, 255, 255];
                    }
                });
                ui.end_row();
                ui.label("Shadow");
                ui.horizontal(|ui| {
                    ui.checkbox(&mut c.shadow, "");
                    ui.add_enabled(c.shadow, egui::Slider::new(&mut c.shadow_strength, 0.1..=1.0).text("darkness"));
                });
                ui.end_row();
                ui.label("Size");
                ui.add(egui::Slider::new(&mut c.scale, 0.5..=2.0));
                ui.end_row();
                ui.label("Opacity");
                ui.add(egui::Slider::new(&mut c.opacity, 0.2..=1.0));
                ui.end_row();
            });
            if ui.button("Reset clock style").clicked() {
                *c = animashun_core::config::ClockConfig {
                    enabled: true,
                    hour_24: c.hour_24,
                    show_date: c.show_date,
                    position: c.position,
                    ..Default::default()
                };
            }
        });
        ui.label(
            RichText::new("The clock is redrawn once a minute and not at all while the wallpaper is paused.").weak(),
        );

        ui.add_space(16.0);
        ui.heading("Music visualiser");
        let v = &mut self.config.widgets.visualiser;
        ui.checkbox(&mut v.enabled, "Show a music visualiser over the wallpaper");
        ui.add_enabled_ui(v.enabled, |ui| {
            egui::Grid::new("visualiser").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                ui.label("Style");
                ui.horizontal(|ui| {
                    ui.radio_value(&mut v.style, VisualiserStyle::Bars, "bars");
                    ui.radio_value(&mut v.style, VisualiserStyle::Mirrored, "mirrored");
                    ui.radio_value(&mut v.style, VisualiserStyle::Dots, "dots");
                    ui.radio_value(&mut v.style, VisualiserStyle::Wave, "wave");
                });
                ui.end_row();
                ui.label("Position");
                ui.horizontal(|ui| {
                    ui.radio_value(&mut v.position, Edge::Bottom, "bottom");
                    ui.radio_value(&mut v.position, Edge::Center, "middle");
                    ui.radio_value(&mut v.position, Edge::Top, "top");
                });
                ui.end_row();
                ui.label("Colours");
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(!v.rainbow, |ui| {
                        ui.color_edit_button_srgb(&mut v.color_low);
                        ui.label("to");
                        ui.color_edit_button_srgb(&mut v.color_high);
                    });
                    ui.checkbox(&mut v.rainbow, "rainbow");
                });
                ui.end_row();
                ui.label("Bars");
                ui.add(egui::Slider::new(&mut v.bars, 8..=128));
                ui.end_row();
                ui.label("Bar thickness");
                ui.add(egui::Slider::new(&mut v.bar_fill, 0.1..=1.0));
                ui.end_row();
                ui.label("Height");
                ui.add(
                    egui::Slider::new(&mut v.height, 0.05..=0.8).custom_formatter(|x, _| format!("{:.0}%", x * 100.0)),
                );
                ui.end_row();
                ui.label("Width");
                ui.add(
                    egui::Slider::new(&mut v.width, 0.2..=1.0).custom_formatter(|x, _| format!("{:.0}%", x * 100.0)),
                );
                ui.end_row();
                ui.label("Sensitivity");
                ui.add(egui::Slider::new(&mut v.sensitivity, 0.25..=4.0).logarithmic(true));
                ui.end_row();
                ui.label("Opacity");
                ui.add(egui::Slider::new(&mut v.opacity, 0.1..=1.0));
                ui.end_row();
            });
            ui.add_space(6.0);
            preview_visualiser(ui, v);
            if ui.button("Reset visualiser").clicked() {
                *v = VisualiserConfig { enabled: true, ..Default::default() };
            }
        });
        ui.label(
            RichText::new(
                "It listens to what your speakers play, only while it is on screen. Paused wallpapers stop listening.",
            )
            .weak(),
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
            // Status messages sit above the content so they never scroll away.
            if let Some((msg, is_error)) = &self.message {
                let color = if *is_error { Color32::from_rgb(220, 90, 90) } else { ui.visuals().weak_text_color() };
                ui.label(RichText::new(msg).color(color));
                ui.add_space(4.0);
            }
            // Content is never wider than the window: it wraps and scrolls down.
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.set_max_width(ui.available_width());
                match self.tab {
                    Tab::Wallpapers => self.wallpapers_tab(ui),
                    Tab::Performance => self.performance_tab(ui),
                    Tab::Pausing => self.pausing_tab(ui),
                    Tab::Widgets => self.widgets_tab(ui),
                }
            });
        });
    }
}

/// A small animated preview of the visualiser with made-up audio, drawn
/// with egui. It repaints only while it is on screen.
fn preview_visualiser(ui: &mut egui::Ui, v: &VisualiserConfig) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width().min(480.0), 110.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, Color32::from_rgb(14, 12, 24));
    let t = ui.input(|i| i.time) as f32;
    ui.ctx().request_repaint_after(Duration::from_millis(33));

    // Fake music: a bass bump that pulses plus some moving ripples.
    let level = |x: f32| {
        let beat = (t * 2.1).sin().max(0.0).powi(3);
        let bass = (1.0 - x * 3.0).max(0.0) * (0.5 + 0.5 * beat);
        let ripple = 0.35 + 0.25 * (x * 13.0 + t * 3.0).sin() * (x * 5.0 - t * 1.7).cos();
        ((bass + ripple * (1.0 - x * 0.5)) * v.sensitivity).clamp(0.0, 1.0)
    };
    let color = |x: f32, g: f32| {
        let c = if v.rainbow {
            let h = |o: f32| ((0.55 + 0.45 * (std::f32::consts::TAU * (x * 0.85 + o)).cos()) * 255.0) as u8;
            [h(0.0), h(0.33), h(0.67)]
        } else {
            let m = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * g.clamp(0.0, 1.0)) as u8;
            [m(v.color_low[0], v.color_high[0]), m(v.color_low[1], v.color_high[1]), m(v.color_low[2], v.color_high[2])]
        };
        Color32::from_rgba_unmultiplied(c[0], c[1], c[2], (v.opacity * 255.0) as u8)
    };
    let inner = rect.shrink(8.0);
    let n = v.bars as usize;
    let slot = inner.width() / n as f32;
    let (base, dir) = match v.position {
        Edge::Bottom => (inner.bottom(), -1.0),
        Edge::Top => (inner.top(), 1.0),
        Edge::Center => (inner.center().y, -1.0),
    };
    let full = if v.position == Edge::Center { inner.height() / 2.0 } else { inner.height() };
    match v.style {
        VisualiserStyle::Wave => {
            let points: Vec<egui::Pos2> = (0..=96)
                .map(|i| {
                    let x = i as f32 / 96.0;
                    let w = ((x * 31.0 + t * 9.0).sin() * 0.6 + (x * 7.0 - t * 4.0).sin() * 0.4) * level(x);
                    egui::pos2(inner.left() + x * inner.width(), inner.center().y - w * inner.height() / 2.0)
                })
                .collect();
            painter.add(egui::Shape::line(points, egui::Stroke::new(2.0, color(0.5, 0.7))));
        }
        style => {
            for i in 0..n {
                let x = (i as f32 + 0.5) / n as f32;
                let h = level(x) * full;
                let cx = inner.left() + slot * (i as f32 + 0.5);
                let w = (slot * v.bar_fill).max(1.0);
                let c = color(x, level(x));
                match style {
                    VisualiserStyle::Dots => {
                        painter.circle_filled(egui::pos2(cx, base + dir * h), (w / 2.0).max(1.5), c);
                    }
                    VisualiserStyle::Mirrored => {
                        let half = level(x) * inner.height() / 2.0;
                        let y = inner.center().y;
                        painter.rect_filled(
                            egui::Rect::from_min_max(
                                egui::pos2(cx - w / 2.0, y - half),
                                egui::pos2(cx + w / 2.0, y + half),
                            ),
                            0.0,
                            c,
                        );
                    }
                    _ => {
                        let (a, b) = (base, base + dir * h);
                        painter.rect_filled(
                            egui::Rect::from_min_max(
                                egui::pos2(cx - w / 2.0, a.min(b)),
                                egui::pos2(cx + w / 2.0, a.max(b)),
                            ),
                            0.0,
                            c,
                        );
                        if v.position == Edge::Center {
                            painter.rect_filled(
                                egui::Rect::from_min_max(
                                    egui::pos2(cx - w / 2.0, base),
                                    egui::pos2(cx + w / 2.0, base + h),
                                ),
                                0.0,
                                c,
                            );
                        }
                    }
                }
            }
        }
    }
    painter.text(
        rect.right_top() + egui::vec2(-6.0, 4.0),
        egui::Align2::RIGHT_TOP,
        "preview",
        egui::FontId::proportional(11.0),
        Color32::from_gray(120),
    );
}
