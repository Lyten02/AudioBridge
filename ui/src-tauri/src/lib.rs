//! The shell around the web screen: a window (Linux) or an activity (Android) and a pipe for the lines of
//! docs/UI-CONTRACT.md. It never looks inside them. `link` is the platform's end of the pipe.

use serde::Serialize;
use tauri::{ipc::Channel, State};

#[cfg_attr(target_os = "android", path = "link_android.rs")]
#[cfg_attr(target_os = "linux", path = "link_linux.rs")]
mod link;
#[cfg(target_os = "linux")]
mod launch_linux;
#[cfg(target_os = "linux")]
mod window_linux;

/// Mirrors `LinkEvent` of ui/src/link/link.ts.
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum LinkEvent {
    Up,
    Down,
    Line { line: String },
}

/// Mirrors `LaunchOptions` of ui/src/link/link.ts.
#[derive(Clone, Debug, Default, Serialize)]
pub struct LaunchOptions {
    pub pair: bool,
    pub fake: Option<String>,
}

#[tauri::command]
fn launch_options(options: State<'_, LaunchOptions>) -> LaunchOptions {
    options.inner().clone()
}

#[tauri::command]
fn link_open(link: State<'_, link::Link>, events: Channel<LinkEvent>) -> Result<(), String> {
    link.open(events)
}

#[tauri::command]
fn link_send(link: State<'_, link::Link>, json: String) -> Result<(), String> {
    link.send(json)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![launch_options, link_open, link_send]);
    // Each platform manages its `Link` and `LaunchOptions` and opens its window here.
    link::configure(builder)
        .run(tauri::generate_context!())
        .expect("the AudioBridge window could not start");
}
