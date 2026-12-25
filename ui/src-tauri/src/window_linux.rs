//! The window. One instance per session: a second launch is handed over D-Bus to the running one, which raises its
//! window (`--pair`: with the pairing code). `--fake` (developer samples) runs beside the real window.

use std::process::{Command, Stdio};

use gtk::gio::{self, prelude::*};
use gtk::{gdk, glib};
use tauri::webview::{Color, NewWindowResponse, PageLoadEvent};
use tauri::{AppHandle, Builder, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Wry};
use webkit2gtk::WebViewExt;

use crate::LaunchOptions;

/// D-Bus name of the running window.
const INSTANCE: &str = "app.audiobridge.ui";
/// Wayland app id and X11 window class: window rules and the desktop file of AudioBridge match it.
const WINDOW_CLASS: &str = "audiobridge";
/// The window of `capabilities/main.json`.
const LABEL: &str = "main";
/// D-Bus action of a later launch and event of the page (ui/src/link/tauri.ts).
const PAIR: &str = "pair";
/// Everything fits without scrolling, the taps of a single earbud included.
const SIZE: (f64, f64) = (728.0, 592.0);
/// The page's own background, so that nothing brighter is ever on screen.
const BACKGROUND: Color = Color(0x10, 0x13, 0x14, 0xff);

/// Does not return when a running window has taken this launch over.
pub fn configure(builder: Builder<Wry>, options: &LaunchOptions) -> Builder<Wry> {
    avoid_nvidia_buffers();
    glib::set_prgname(Some(WINDOW_CLASS));
    let instance = options.fake.is_none().then(|| glib::thread_guard::ThreadGuard::new(claim(options.pair)));
    builder.setup(move |app| {
        // GTK has started and taken the program name as the class; X11 reads this, Wayland the program name.
        gdk::set_program_class(WINDOW_CLASS);
        open(app.handle())?;
        if let Some(instance) = instance {
            serve(instance.into_inner(), app.handle());
        }
        Ok(())
    })
}

/// WebKitGTK hands frames over in GPU buffers (DMABUF). With NVIDIA's driver on Wayland the compositor then ends the
/// window after its first frame ("Error 71", bugs.webkit.org/show_bug.cgi?id=324551, fixed in 2.54.3), and crashes in
/// the driver itself are reported beyond that. Painted on the CPU this small window costs no more there and takes less
/// memory. Elsewhere the default stays, and so does a value set by the user. Must run before any thread starts.
fn avoid_nvidia_buffers() {
    const DISABLE: &str = "WEBKIT_DISABLE_DMABUF_RENDERER";
    if std::env::var_os(DISABLE).is_none() && std::path::Path::new("/proc/driver/nvidia/version").exists() {
        std::env::set_var(DISABLE, "1");
    }
}

/// Becomes the one instance, or passes the launch to it and ends the process. Without a session bus every launch
/// opens its own window.
fn claim(pair: bool) -> gio::Application {
    let instance = gio::Application::new(Some(INSTANCE), gio::ApplicationFlags::empty());
    // Before registration: the actions are announced with it.
    instance.add_action(&gio::SimpleAction::new(PAIR, None));
    if let Err(e) = instance.register(gio::Cancellable::NONE) {
        eprintln!("level=warn component=window phase=register reason=\"{e}\"");
        return instance;
    }
    if !instance.is_remote() {
        return instance;
    }
    if pair {
        instance.activate_action(PAIR, None);
    } else {
        instance.activate();
    }
    // Both calls only queue a message.
    let sent = instance.dbus_connection().map(|bus| bus.flush_sync(gio::Cancellable::NONE));
    if let Some(Err(e)) = sent {
        eprintln!("audiobridge-ui: the running window does not answer: {e}");
        std::process::exit(1);
    }
    std::process::exit(0);
}

/// Answers later launches. They arrive on the GTK main loop.
fn serve(instance: gio::Application, app: &AppHandle) {
    let handle = app.clone();
    instance.connect_activate(move |_| raise(&handle));
    if let Some(pair) = instance.lookup_action(PAIR).and_downcast::<gio::SimpleAction>() {
        let handle = app.clone();
        pair.connect_activate(move |_, _| {
            raise(&handle);
            if let Err(e) = handle.emit_to(LABEL, PAIR, ()) {
                eprintln!("level=warn component=window phase=pair reason=\"{e}\"");
            }
        });
    }
    // Holds the D-Bus name until the process ends.
    std::mem::forget(instance);
}

fn open(app: &AppHandle) -> tauri::Result<()> {
    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::default())
        .title("AudioBridge")
        .inner_size(SIZE.0, SIZE.1)
        .background_color(BACKGROUND)
        // Shown with the page in it, see `on_page_load`.
        .visible(false)
        // Nothing to keep between launches: no cookies, storage or cache on disk.
        .incognito(true)
        .disable_drag_drop_handler()
        .on_navigation(|url| url.scheme() == "tauri" || cfg!(dev))
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .on_page_load(|window, page| {
            if page.event() == PageLoadEvent::Finished {
                report(window.show());
            }
        })
        .build()?;
    window.with_webview(|webview| {
        let webview = webview.inner();
        webview.connect_context_menu(|_, _, _, _| true);
    })
}

/// A Wayland client may not focus itself without a token from the launcher, and Hyprland (Omarchy) ignores even that
/// by default, so there the compositor is asked directly.
fn raise(app: &AppHandle) {
    let Some(window) = app.get_webview_window(LABEL) else { return };
    focus(&window);
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() {
        return;
    }
    let request = format!("hl.dsp.focus({{ window = \"pid:{}\" }})", std::process::id());
    let hyprctl = Command::new("hyprctl").args(["dispatch", &request]).stdin(Stdio::null()).stdout(Stdio::null()).spawn();
    match hyprctl {
        // Reaped off the main loop.
        Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
        Err(e) => eprintln!("level=warn component=window phase=raise reason=\"hyprctl: {e}\""),
    }
}

fn focus(window: &WebviewWindow) {
    report(window.unminimize());
    report(window.set_focus());
}

fn report(result: tauri::Result<()>) {
    if let Err(e) = result {
        eprintln!("level=warn component=window phase=show reason=\"{e}\"");
    }
}
