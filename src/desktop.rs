//! Windows integration: single instance, notification area icon and toast notifications.

use crate::i18n::t;
use std::sync::mpsc;

use anyhow::{Context, Result};
use tauri_winrt_notification::Toast;
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};
use windows_sys::Win32::{
    Foundation::{ERROR_ALREADY_EXISTS, GetLastError},
    System::{
        Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW},
        Threading::{
            CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent,
            WaitForSingleObject,
        },
    },
};

/// Identifies the application to Windows notifications.
const APP_ID: &str = "WhatsRustApp";

/// Something the user did outside the window.
pub enum Request {
    Show,
    Open(String),
    Quit,
    /// The menu item about message text in notifications was clicked.
    TogglePreviews,
}

#[derive(Clone)]
pub struct Requests {
    sender: mpsc::Sender<Request>,
    wake: eframe::egui::Context,
}

impl Requests {
    pub fn new(wake: eframe::egui::Context) -> (Self, mpsc::Receiver<Request>) {
        let (sender, receiver) = mpsc::channel();
        (Self { sender, wake }, receiver)
    }

    fn send(&self, request: Request) {
        // Fails only while the application is closing.
        let _ = self.sender.send(request);
        self.wake.request_repaint();
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

const SHOW_EVENT: &str = "Local\\WhatsRustApp-show";

/// Returns `false` if another instance runs, after asking it to show its window.
pub fn claim_single_instance() -> bool {
    let mutex = wide("Local\\WhatsRustApp");
    let event = wide(SHOW_EVENT);
    // SAFETY: names are NUL terminated. The mutex handle is intentionally kept until exit.
    unsafe {
        let handle = CreateMutexW(std::ptr::null(), 0, mutex.as_ptr());
        if !handle.is_null() && GetLastError() != ERROR_ALREADY_EXISTS {
            return true;
        }
        let show = OpenEventW(EVENT_MODIFY_STATE, 0, event.as_ptr());
        if !show.is_null() {
            SetEvent(show);
        }
        false
    }
}

/// Listens for later launches of the application.
pub fn watch_for_launches(requests: Requests) {
    let event = wide(SHOW_EVENT);
    // SAFETY: the name is NUL terminated; the auto-reset event lives as long as the process.
    let handle = unsafe { CreateEventW(std::ptr::null(), 0, 0, event.as_ptr()) };
    if handle.is_null() {
        log::warn!("could not listen for other launches");
        return;
    }
    let handle = handle as usize;
    std::thread::spawn(move || {
        // SAFETY: the handle is never closed.
        while unsafe { WaitForSingleObject(handle as _, INFINITE) } == 0 {
            requests.send(Request::Show);
        }
    });
}

/// Writes the per-user registry entry Windows needs to attribute notifications to us.
pub fn register_notifications() {
    let key = wide(&format!("Software\\Classes\\AppUserModelId\\{APP_ID}"));
    let name = wide("DisplayName");
    let value = wide("WhatsRustApp");
    // SAFETY: all strings are NUL terminated and the size matches the value buffer in bytes.
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            REG_SZ,
            value.as_ptr().cast(),
            (value.len() * 2) as u32,
        )
    };
    if status != 0 {
        log::warn!("could not register for notifications (error {status})");
    }
}

pub fn notify(requests: &Requests, chat: &str, title: &str, body: &str) {
    let requests = requests.clone();
    let chat = chat.to_owned();
    let body: String = body.chars().take(160).collect();
    let shown = Toast::new(APP_ID)
        .title(title)
        .text1(&body)
        .on_activated(move |_| {
            requests.send(Request::Open(chat.clone()));
            Ok(())
        })
        .show();
    if let Err(error) = shown {
        log::warn!("could not show a notification: {error}");
    }
}

pub struct Tray {
    icon: TrayIcon,
    previews: CheckMenuItem,
    unread: u32,
}

/// A speech bubble drawn in code, with a red dot when something is unread.
fn icon(unread: bool) -> Result<Icon> {
    const SIZE: u32 = 32;
    let mut pixels = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let distance = |cx: f32, cy: f32| (x as f32 - cx).hypot(y as f32 - cy);
            let color = if unread && distance(24.0, 8.0) < 7.0 {
                [230, 50, 50, 255]
            } else if distance(15.5, 15.5) < 14.0 {
                let line = (11..=20).contains(&y) && y % 4 == 3 && (9..=22).contains(&x);
                if line {
                    [255, 255, 255, 255]
                } else {
                    [0, 150, 120, 255]
                }
            } else {
                [0, 0, 0, 0]
            };
            pixels.extend_from_slice(&color);
        }
    }
    Icon::from_rgba(pixels, SIZE, SIZE).context("building the tray icon")
}

impl Tray {
    /// Must be called on the thread that runs the window's message loop.
    pub fn new(requests: Requests, hide_previews: bool) -> Result<Self> {
        let open = MenuItem::new(t("Open"), true, None);
        let previews = CheckMenuItem::new(
            t("Hide message text in notifications"),
            true,
            hide_previews,
            None,
        );
        let quit = MenuItem::new(t("Quit"), true, None);
        let menu = Menu::new();
        menu.append_items(&[&open, &previews, &PredefinedMenuItem::separator(), &quit])?;

        let (open_id, quit_id) = (open.id().clone(), quit.id().clone());
        let previews_id = previews.id().clone();
        let for_menu = requests.clone();
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
            if event.id == open_id {
                for_menu.send(Request::Show);
            } else if event.id == quit_id {
                for_menu.send(Request::Quit);
            } else if event.id == previews_id {
                for_menu.send(Request::TogglePreviews);
            }
        })));
        TrayIconEvent::set_event_handler(Some(move |event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                requests.send(Request::Show);
            }
        }));

        let icon = TrayIconBuilder::new()
            .with_icon(icon(false)?)
            .with_tooltip(APP_ID)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()?;
        Ok(Self {
            icon,
            previews,
            unread: 0,
        })
    }

    pub fn set_hide_previews(&self, hide: bool) {
        self.previews.set_checked(hide);
    }

    pub fn set_unread(&mut self, unread: u32) {
        if unread == self.unread {
            return;
        }
        self.unread = unread;
        let tooltip = if unread == 0 {
            APP_ID.to_owned()
        } else {
            format!(
                "{APP_ID}: {}",
                t("{count} unread").replace("{count}", &unread.to_string())
            )
        };
        let updated = icon(unread > 0).and_then(|icon| {
            self.icon.set_icon(Some(icon))?;
            self.icon.set_tooltip(Some(tooltip))?;
            Ok(())
        });
        if let Err(error) = updated {
            log::warn!("could not update the tray icon: {error:#}");
        }
    }
}
