//! The UI thread: window procedure, state and the pause policy loop.

use crate::ipc_server::{self, Envelope, WM_IPC_REQUEST};
use crate::tray::{Action, Tray, WM_TRAY_ACTION};
use crate::worker::{Command, Worker};
use crate::{log, paths};
use animashun_core::Config;
use animashun_core::ipc::{MonitorStatus, Request, Response};
use animashun_core::manifest::{Wallpaper, WallpaperKind};
use animashun_core::policy::{self, Decision, Playback, Reason};
use animashun_platform_win::desktop::{self, DesktopHost};
use animashun_platform_win::hooks::{self, Hooks, WM_SIGNALS_CHANGED};
use animashun_platform_win::monitors::{self, Monitor};
use animashun_platform_win::signals::{self, SessionState};
use animashun_platform_win::system::{self, PowerEvent, SessionEvent};
use animashun_platform_win::{SendHwnd, wide, window};
use animashun_render_d3d11::Size;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, KillTimer, MSG, PostQuitMessage,
    RegisterClassW, SW_SHOWNORMAL, SetTimer, TranslateMessage, WM_DESTROY, WM_DISPLAYCHANGE, WM_POWERBROADCAST,
    WM_TIMER, WM_WTSSESSION_CHANGE, WNDCLASSW, WS_EX_TOOLWINDOW, WS_OVERLAPPED,
};
use windows::core::PCWSTR;

const TIMER_DEBOUNCE: usize = 1;
const TIMER_DEEP_SLEEP: usize = 2;
const TIMER_REBUILD: usize = 3;
const TIMER_FALLBACK: usize = 4;

/// The safety-net re-check while an animated wallpaper plays, in case a
/// hook misses a change. Never armed while paused or for still images.
const FALLBACK_MS: u32 = 2000;
const REBUILD_DELAY_MS: u32 = 500;

struct Screen {
    monitor: Monitor,
    hwnd: HWND,
    worker: Worker,
    wallpaper: Option<Wallpaper>,
    /// What the worker was last told.
    playback: Playback,
    reason: Reason,
}

struct App {
    hwnd: HWND,
    config: Config,
    config_path: PathBuf,
    session: SessionState,
    screens: Vec<Screen>,
    ipc_rx: Receiver<Envelope>,
    tray: Option<Tray>,
    _hooks: Hooks,
    taskbar_created: u32,
    deep_sleep_armed: bool,
    fallback_armed: bool,
    children: Option<system::ChildJob>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Run `f` on the app state. Re-entrant calls (a Win32 call that sends a
/// message back to us while we hold the state) are skipped.
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|cell| match cell.try_borrow_mut() {
        Ok(mut guard) => guard.as_mut().map(f),
        Err(_) => None,
    })
}

pub fn run() -> i32 {
    crate::log::init(&paths::log_file());
    let Some(_instance) = system::single_instance("Local\\animashun-core") else {
        log!("another animashund is already running");
        return 0;
    };
    system::enable_per_monitor_dpi();

    let hwnd = match create_core_window() {
        Ok(h) => h,
        Err(e) => {
            log!("could not create core window: {e}");
            return 1;
        }
    };

    let config_path = paths::config_file();
    let config = Config::load(&config_path).unwrap_or_else(|e| {
        log!("{e}; using defaults");
        Config::default()
    });

    let (ipc_tx, ipc_rx) = channel();
    ipc_server::spawn(ipc_tx, SendHwnd::new(hwnd));
    system::register_notifications(hwnd);

    let tray = Tray::new(SendHwnd::new(hwnd)).map_err(|e| log!("tray icon failed: {e}")).ok();
    let app = App {
        hwnd,
        config,
        config_path,
        session: SessionState { remote_session: system::is_remote_session(), ..Default::default() },
        screens: Vec::new(),
        ipc_rx,
        tray,
        _hooks: hooks::install(hwnd),
        taskbar_created: system::taskbar_created_message(),
        deep_sleep_armed: false,
        fallback_armed: false,
        children: system::ChildJob::new().map_err(|e| log!("job object: {e}")).ok(),
    };
    APP.with(|cell| *cell.borrow_mut() = Some(app));
    with_app(|app| {
        app.rebuild();
        app.evaluate();
    });
    log!("animashund started");

    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    // Stop render threads and destroy windows before exit.
    APP.with(|cell| {
        if let Some(mut app) = cell.borrow_mut().take() {
            app.teardown();
        }
    });
    log!("animashund stopped");
    0
}

fn create_core_window() -> windows::core::Result<HWND> {
    let class = wide("AnimashunCore");
    unsafe {
        let hinstance = GetModuleHandleW(None)?;
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc);
        // A hidden top-level window (not message-only), because broadcasts
        // such as WM_DISPLAYCHANGE and TaskbarCreated only reach top-level
        // windows.
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            PCWSTR(class.as_ptr()),
            PCWSTR(class.as_ptr()),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let handled = match msg {
        WM_SIGNALS_CHANGED => with_app(App::schedule_evaluate).is_some(),
        WM_TIMER => with_app(|app| app.on_timer(wp.0)).is_some(),
        WM_IPC_REQUEST => with_app(App::drain_ipc).is_some(),
        WM_TRAY_ACTION => {
            if let Some(action) = Action::from_wparam(wp.0) {
                with_app(|app| app.on_tray(action));
            }
            true
        }
        WM_POWERBROADCAST => {
            if let Some(ev) = system::parse_power_broadcast(wp, lp) {
                with_app(|app| app.on_power(ev));
            }
            false // Let DefWindowProc return TRUE.
        }
        WM_WTSSESSION_CHANGE => {
            if let Some(ev) = system::parse_session_change(wp) {
                with_app(|app| app.on_session(ev));
            }
            true
        }
        WM_DISPLAYCHANGE => with_app(App::schedule_rebuild).is_some(),
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            true
        }
        m => {
            let taskbar = with_app(|app| app.taskbar_created).unwrap_or(0);
            if taskbar != 0 && m == taskbar {
                log!("Explorer restarted; re-attaching");
                with_app(App::schedule_rebuild);
                true
            } else {
                false
            }
        }
    };
    if handled { LRESULT(0) } else { unsafe { DefWindowProcW(hwnd, msg, wp, lp) } }
}

fn size_of_rect(r: animashun_core::geom::Rect) -> Size {
    Size { width: r.width().max(1) as u32, height: r.height().max(1) as u32 }
}

fn load_wallpaper(path: Option<&std::path::Path>) -> Option<Wallpaper> {
    let path = path?;
    Wallpaper::load(path).map_err(|e| log!("{e}")).ok()
}

/// Kinds whose players are not built yet. Without a preview image they
/// would only show a blank screen, so refuse them with a clear reason.
fn not_playable_yet(wp: &Wallpaper) -> Option<String> {
    if wp.kind() == WallpaperKind::Shader {
        // Translation is quick and gives the user the exact error.
        return crate::players::shader::translate(&wp.entry_path()).err().map(|e| format!("shader error:\n{e}"));
    }
    if crate::worker::is_playable(wp.kind()) {
        return None;
    }
    let (what, milestone) = match wp.kind() {
        WallpaperKind::Web => ("Web", "v1.1"),
        _ => ("This kind of", "a later milestone"),
    };
    if wp.preview_path().is_some_and(|p| p.is_file()) {
        return None; // The preview is shown until the player exists.
    }
    Some(format!(
        "{what} wallpapers aren't supported yet; they arrive in milestone {milestone}. \
         Use an image (PNG, JPEG, WebP, BMP) for now."
    ))
}

impl App {
    // ---- screens -------------------------------------------------------

    fn teardown(&mut self) {
        for s in self.screens.drain(..) {
            drop(s.worker); // joins the render thread first
            window::destroy(s.hwnd);
        }
    }

    /// Recreate every wallpaper window. Called at start, after a display
    /// change and after Explorer restarts.
    fn rebuild(&mut self) {
        self.teardown();
        let Some(host) = desktop::find_host() else {
            log!("could not find the desktop window; will retry when Explorer restarts");
            return;
        };
        log!("desktop layout: {:?}", host.layout);
        for monitor in monitors::enumerate() {
            match self.make_screen(&host, monitor) {
                Ok(screen) => self.screens.push(screen),
                Err(e) => log!("could not create wallpaper window: {e}"),
            }
        }
    }

    fn make_screen(&self, host: &DesktopHost, monitor: Monitor) -> windows::core::Result<Screen> {
        let hwnd = window::create()?;
        host.attach(hwnd)?;
        window::place(hwnd, host.screen_to_client(monitor.bounds))?;
        let worker = Worker::spawn(&monitor.id, SendHwnd::new(hwnd), size_of_rect(monitor.bounds));
        let wallpaper = load_wallpaper(self.config.wallpapers.for_monitor(&monitor.id));
        worker.send(Command::Clock(self.clock_config()));
        worker.send(Command::Visualiser(self.visualiser_config()));
        worker.send(Command::Show {
            wallpaper: wallpaper.clone().map(Box::new),
            render_scale: self.config.playback.render_scale,
        });
        log!("monitor {} at {:?}", monitor.id, monitor.bounds);
        Ok(Screen { monitor, hwnd, worker, wallpaper, playback: Playback::Pause, reason: Reason::Visible })
    }

    fn clock_config(&self) -> Option<animashun_core::config::ClockConfig> {
        let c = &self.config.widgets.clock;
        c.enabled.then(|| c.clone())
    }

    fn visualiser_config(&self) -> Option<animashun_core::config::VisualiserConfig> {
        let v = &self.config.widgets.visualiser;
        v.enabled.then(|| v.clone())
    }

    fn reload_wallpapers(&mut self) {
        let clock = self.clock_config();
        let vis = self.visualiser_config();
        for s in &mut self.screens {
            s.worker.send(Command::Clock(clock.clone()));
            s.worker.send(Command::Visualiser(vis.clone()));
            s.wallpaper = load_wallpaper(self.config.wallpapers.for_monitor(&s.monitor.id));
            s.worker.send(Command::Show {
                wallpaper: s.wallpaper.clone().map(Box::new),
                render_scale: self.config.playback.render_scale,
            });
        }
    }

    // ---- timers ------------------------------------------------------------

    fn set_timer(&self, id: usize, ms: u32) {
        unsafe { SetTimer(Some(self.hwnd), id, ms, None) };
    }

    fn kill_timer(&self, id: usize) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), id);
        }
    }

    /// Restarting the same timer id resets it, which is the debounce.
    fn schedule_evaluate(&mut self) {
        self.set_timer(TIMER_DEBOUNCE, self.config.playback.debounce_ms);
    }

    fn schedule_rebuild(&mut self) {
        self.set_timer(TIMER_REBUILD, REBUILD_DELAY_MS);
    }

    fn on_timer(&mut self, id: usize) {
        match id {
            TIMER_DEBOUNCE | TIMER_FALLBACK => {
                if id == TIMER_DEBOUNCE {
                    self.kill_timer(TIMER_DEBOUNCE);
                }
                self.evaluate();
            }
            TIMER_DEEP_SLEEP => {
                self.kill_timer(TIMER_DEEP_SLEEP);
                self.deep_sleep_armed = false;
                self.deep_sleep_paused();
            }
            TIMER_REBUILD => {
                self.kill_timer(TIMER_REBUILD);
                self.rebuild();
                self.evaluate();
            }
            _ => {}
        }
    }

    // ---- policy ------------------------------------------------------------

    fn evaluate(&mut self) {
        let monitors: Vec<Monitor> = self.screens.iter().map(|s| s.monitor.clone()).collect();
        let signals = signals::gather(&monitors, self.session);
        let decisions = policy::decide(&self.config.pause, self.config.playback.fps_cap, &signals);
        self.apply(decisions);
    }

    fn apply(&mut self, decisions: Vec<Decision>) {
        let mut went_deep = false;
        for d in decisions {
            let Some(s) = self.screens.iter_mut().find(|s| s.monitor.id == d.monitor) else { continue };
            // Never step down from deep sleep to a light pause.
            let next = match (s.playback, d.playback) {
                (Playback::DeepSleep, Playback::Pause) => Playback::DeepSleep,
                (_, p) => p,
            };
            if next != s.playback {
                log!("{}: {:?} -> {:?} ({:?})", s.monitor.id, s.playback, next, d.reason);
                s.worker.send(Command::Playback(next));
                went_deep |= next == Playback::DeepSleep;
                s.playback = next;
            }
            s.reason = d.reason;
        }
        if went_deep {
            system::trim_working_set();
        }

        let any_light_pause = self.screens.iter().any(|s| s.playback == Playback::Pause);
        if any_light_pause && !self.deep_sleep_armed {
            self.set_timer(TIMER_DEEP_SLEEP, self.config.playback.deep_sleep_after_secs.saturating_mul(1000));
            self.deep_sleep_armed = true;
        } else if !any_light_pause && self.deep_sleep_armed {
            self.kill_timer(TIMER_DEEP_SLEEP);
            self.deep_sleep_armed = false;
        }

        let animated_playing = self
            .screens
            .iter()
            .any(|s| s.playback.is_playing() && s.wallpaper.as_ref().is_some_and(|w| w.kind() != WallpaperKind::Image));
        if animated_playing != self.fallback_armed {
            if animated_playing {
                self.set_timer(TIMER_FALLBACK, FALLBACK_MS);
            } else {
                self.kill_timer(TIMER_FALLBACK);
            }
            self.fallback_armed = animated_playing;
        }
    }

    fn deep_sleep_paused(&mut self) {
        let mut any = false;
        for s in &mut self.screens {
            if s.playback == Playback::Pause {
                s.worker.send(Command::Playback(Playback::DeepSleep));
                s.playback = Playback::DeepSleep;
                any = true;
            }
        }
        if any {
            log!("paused screens entered deep sleep");
            system::trim_working_set();
        }
    }

    // ---- OS notifications -------------------------------------------------

    fn on_power(&mut self, ev: PowerEvent) {
        match ev {
            PowerEvent::DisplayOff => self.session.display_off = true,
            PowerEvent::DisplayOn => self.session.display_off = false,
            PowerEvent::PowerChanged => {}
        }
        self.schedule_evaluate();
    }

    fn on_session(&mut self, ev: SessionEvent) {
        match ev {
            SessionEvent::Locked => self.session.locked = true,
            SessionEvent::Unlocked => self.session.locked = false,
            SessionEvent::RemoteConnected => self.session.remote_session = true,
            SessionEvent::RemoteDisconnected => self.session.remote_session = false,
        }
        self.schedule_evaluate();
    }

    // ---- user actions -----------------------------------------------------

    fn set_user_paused(&mut self, paused: bool) {
        self.session.user_paused = paused;
        if let Some(t) = &self.tray {
            t.set_paused(paused);
        }
        self.evaluate();
    }

    fn reload_config(&mut self) -> Result<(), String> {
        let cfg = Config::load(&self.config_path).map_err(|e| e.to_string())?;
        self.config = cfg;
        self.reload_wallpapers();
        self.evaluate();
        Ok(())
    }

    fn on_tray(&mut self, action: Action) {
        match action {
            Action::TogglePause => self.set_user_paused(!self.session.user_paused),
            Action::Settings => self.open_settings(),
            Action::OpenConfig => {
                if !self.config_path.exists()
                    && let Err(e) = self.config.save(&self.config_path)
                {
                    log!("{e}");
                }
                let verb = wide("open");
                let file = wide(&self.config_path.to_string_lossy());
                unsafe {
                    ShellExecuteW(None, PCWSTR(verb.as_ptr()), PCWSTR(file.as_ptr()), None, None, SW_SHOWNORMAL);
                }
            }
            Action::Reload => {
                if let Err(e) = self.reload_config() {
                    log!("{e}");
                }
            }
            Action::Quit => unsafe {
                let _ = DestroyWindow(self.hwnd);
            },
        }
    }

    /// Start the settings app next to this executable.
    fn open_settings(&mut self) {
        let exe = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("animashun-ui.exe")));
        let Some(exe) = exe.filter(|p| p.is_file()) else {
            log!("animashun-ui.exe not found next to animashund.exe");
            return;
        };
        match std::process::Command::new(&exe).spawn() {
            Ok(child) => {
                if let Some(job) = &self.children
                    && let Err(e) = job.adopt(&child)
                {
                    log!("could not add settings app to job: {e}");
                }
            }
            Err(e) => log!("could not start settings app: {e}"),
        }
    }

    fn drain_ipc(&mut self) {
        while let Ok((request, reply)) = self.ipc_rx.try_recv() {
            let response = self.handle_request(request);
            let _ = reply.send(response);
        }
    }

    fn handle_request(&mut self, request: Request) -> Response {
        match request {
            Request::Set { path, monitor } => {
                match Wallpaper::load(&path) {
                    Err(e) => return Response::Error { message: e.to_string() },
                    Ok(wp) => {
                        if let Some(message) = not_playable_yet(&wp) {
                            return Response::Error { message };
                        }
                    }
                }
                if let Some(id) = &monitor
                    && !self.screens.iter().any(|s| &s.monitor.id == id)
                {
                    return Response::Error { message: format!("no monitor named {id}") };
                }
                let w = &mut self.config.wallpapers;
                match monitor {
                    Some(id) => {
                        w.per_monitor.insert(id, path);
                    }
                    None => {
                        w.default = Some(path);
                        w.per_monitor = BTreeMap::new();
                    }
                }
                if let Err(e) = self.config.save(&self.config_path) {
                    log!("{e}");
                }
                self.reload_wallpapers();
                self.evaluate();
                Response::Ok
            }
            Request::Pause => {
                self.set_user_paused(true);
                Response::Ok
            }
            Request::Resume => {
                self.set_user_paused(false);
                Response::Ok
            }
            Request::Reload => match self.reload_config() {
                Ok(()) => Response::Ok,
                Err(message) => Response::Error { message },
            },
            Request::Status => Response::Status {
                monitors: self
                    .screens
                    .iter()
                    .map(|s| MonitorStatus {
                        id: s.monitor.id.clone(),
                        wallpaper: s.wallpaper.as_ref().map(|w| w.entry_path()),
                        playback: match s.playback {
                            Playback::Play { fps_cap } => format!("play@{fps_cap}"),
                            Playback::Pause => "pause".into(),
                            Playback::DeepSleep => "deep-sleep".into(),
                        },
                        reason: format!("{:?}", s.reason),
                    })
                    .collect(),
            },
            Request::Quit => {
                unsafe {
                    let _ = DestroyWindow(self.hwnd);
                }
                Response::Ok
            }
        }
    }
}
