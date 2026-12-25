//! The screen's end of the pipe on Android: requests go to `UiPlugin` (Kotlin), which streams the lines back into the
//! page's channel itself. The process outlives the screen (the bridge service runs in it), so closing the screen never
//! ends the event loop and a new activity gets a new window.

use std::{error::Error, sync::Mutex};

use serde::Serialize;
use tauri::{
    ipc::Channel,
    plugin::{Builder as PluginBuilder, PluginHandle, TauriPlugin},
    window::Color,
    AppHandle, Builder, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent, Wry,
};

use crate::{LaunchOptions, LinkEvent};

/// The capability of the same name lets this window listen for events.
const WINDOW: &str = "main";
/// `window_background` in res/values/colors.xml: no white frame before the page paints.
const BACKGROUND: Color = Color(0x10, 0x13, 0x14, 0xff);

pub struct Link(PluginHandle<Wry>);

#[derive(Serialize)]
struct Open {
    events: Channel<LinkEvent>,
}

#[derive(Serialize)]
struct Send {
    json: String,
}

impl Link {
    pub fn open(&self, events: Channel<LinkEvent>) -> Result<(), String> {
        self.run("open", Open { events })
    }

    pub fn send(&self, json: String) -> Result<(), String> {
        self.run("send", Send { json })
    }

    /// Blocks until Kotlin has taken the call, which keeps the requests in order.
    fn run(&self, command: &str, args: impl Serialize) -> Result<(), String> {
        self.0.run_mobile_plugin::<()>(command, args).map_err(|e| {
            log_failure(command, &e);
            e.to_string()
        })
    }
}

/// An activity created before the window of the previous one was gone.
#[derive(Default)]
struct WaitingActivity(Mutex<Option<i32>>);

pub fn configure(builder: Builder<Wry>) -> Builder<Wry> {
    builder
        .manage(LaunchOptions::default())
        .manage(WaitingActivity::default())
        .plugin(link_plugin())
        .setup(|app| Ok(open_window(app.handle(), None)?))
}

fn link_plugin() -> TauriPlugin<Wry> {
    PluginBuilder::new("link")
        .setup(|app, api| {
            let plugin = api.register_android_plugin("app.audiobridge", "UiPlugin")?;
            app.manage(Link(plugin));
            Ok(())
        })
        .on_event(|app, event| match event {
            // Leaving the event loop would exit the process and take the bridge service with it.
            RunEvent::ExitRequested { api, .. } => api.prevent_exit(),
            RunEvent::ActivityRequested { activity_id, .. } => {
                if app.get_webview_window(WINDOW).is_some() {
                    *waiting(app) = Some(*activity_id);
                } else {
                    reopen_window(app, *activity_id);
                }
            }
            RunEvent::WindowEvent {
                event: WindowEvent::Destroyed,
                ..
            } => {
                let next = waiting(app).take();
                if let Some(activity_id) = next {
                    reopen_window(app, activity_id);
                }
            }
            _ => {}
        })
        .build()
}

fn waiting(app: &AppHandle) -> std::sync::MutexGuard<'_, Option<i32>> {
    let waiting = app.state::<WaitingActivity>().inner();
    waiting.0.lock().unwrap_or_else(|e| e.into_inner())
}

/// Tauri holds its plugin store locked while a plugin handles an event, and a new window needs that lock.
fn reopen_window(app: &AppHandle, activity_id: i32) {
    let app = app.clone();
    std::thread::spawn(move || {
        if let Err(e) = open_window(&app, Some(activity_id)) {
            log_failure("window", &e);
        }
    });
}

fn open_window(app: &AppHandle, activity_id: Option<i32>) -> tauri::Result<()> {
    let mut window = WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::default()).background_color(BACKGROUND);
    if let Some(id) = activity_id {
        window = window.activity_id(id);
    }
    window.build().map(drop)
}

/// Standard error of the app goes to logcat.
fn log_failure(phase: &str, error: &dyn Error) {
    eprintln!("level=error component=ui phase={phase} reason=\"{error}\"");
}
