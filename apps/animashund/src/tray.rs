//! Tray icon and menu. Menu clicks are forwarded to the core window as
//! messages, so they are handled on the UI thread like everything else.

use animashun_platform_win::SendHwnd;
use std::sync::Arc;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// Posted to the core window with the action in `wParam`.
pub const WM_TRAY_ACTION: u32 = WM_APP + 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum Action {
    TogglePause = 1,
    OpenConfig = 2,
    Reload = 3,
    Quit = 4,
    Settings = 5,
}

const ALL: [Action; 5] = [Action::TogglePause, Action::Settings, Action::OpenConfig, Action::Reload, Action::Quit];

impl Action {
    pub fn from_wparam(w: usize) -> Option<Self> {
        Some(match w {
            1 => Action::TogglePause,
            2 => Action::OpenConfig,
            3 => Action::Reload,
            4 => Action::Quit,
            5 => Action::Settings,
            _ => return None,
        })
    }

    fn id(self) -> &'static str {
        match self {
            Action::TogglePause => "pause",
            Action::OpenConfig => "config",
            Action::Reload => "reload",
            Action::Quit => "quit",
            Action::Settings => "settings",
        }
    }
}

pub struct Tray {
    _icon: TrayIcon,
    pause_item: CheckMenuItem,
}

impl Tray {
    pub fn new(ui: SendHwnd) -> Result<Self, String> {
        let menu = Menu::new();
        let pause_item = CheckMenuItem::with_id(Action::TogglePause.id(), "&Pause wallpaper", true, false, None);
        let settings = MenuItem::with_id(Action::Settings.id(), "&Settings…", true, None);
        let open = MenuItem::with_id(Action::OpenConfig.id(), "Open &config file", true, None);
        let reload = MenuItem::with_id(Action::Reload.id(), "&Reload config", true, None);
        let quit = MenuItem::with_id(Action::Quit.id(), "&Quit", true, None);
        menu.append_items(&[
            &pause_item,
            &PredefinedMenuItem::separator(),
            &settings,
            &open,
            &reload,
            &PredefinedMenuItem::separator(),
            &quit,
        ])
        .map_err(|e| e.to_string())?;

        MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
            let action = ALL.into_iter().find(|a| e.id.0 == a.id());
            if let Some(a) = action {
                unsafe {
                    let _ = PostMessageW(Some(ui.hwnd()), WM_TRAY_ACTION, WPARAM(a as usize), LPARAM(0));
                }
            }
        })));

        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("Animashun")
            .with_icon(make_icon())
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self { _icon: icon, pause_item })
    }

    pub fn set_paused(&self, paused: bool) {
        self.pause_item.set_checked(paused);
    }
}

/// A 32x32 icon drawn in code, so no image assets ship in the binary:
/// a soft teal-to-violet disc.
fn make_icon() -> Icon {
    const N: u32 = 32;
    let mut rgba = Vec::with_capacity((N * N * 4) as usize);
    let c = (N as f32 - 1.0) / 2.0;
    for y in 0..N {
        for x in 0..N {
            let (dx, dy) = (x as f32 - c, y as f32 - c);
            let d = (dx * dx + dy * dy).sqrt();
            let alpha = (c + 0.5 - d).clamp(0.0, 1.0);
            let t = y as f32 / (N - 1) as f32;
            let r = (40.0 + 120.0 * t) as u8;
            let g = (200.0 - 120.0 * t) as u8;
            let b = (190.0 + 50.0 * t) as u8;
            rgba.extend_from_slice(&[r, g, b, (alpha * 255.0) as u8]);
        }
    }
    Icon::from_rgba(rgba, N, N).expect("valid icon")
}
