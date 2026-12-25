//! AudioBridge for Windows and Linux: streams PC audio to the paired phone and exposes the phone
//! microphone as a PC microphone (VB-CABLE on Windows, a PipeWire virtual source on Linux).
//! Lives in the notification area / tray.
//!
//! Command line:
//! * `--background` — start hidden in the tray (used by the autostart entry).
//! * `--print-pairing` — print the pairing URI (the QR content) to stdout and exit. If AudioBridge
//!   is already running, prints the URI the running instance published to `pairing.txt` in the
//!   data directory; otherwise starts the server just long enough to obtain it.
//! * `--no-install` (Windows) — run from the current location instead of self-installing
//!   (release builds started from anywhere else copy themselves to
//!   `%LOCALAPPDATA%\Programs\AudioBridge`, register autostart there, launch that copy and exit).
//! * `--quit` (Linux) — ask the running instance to exit (used by the package scripts).
//! * `ctl …` (Linux) — query and control the running instance (`ctl --help`, docs/UI-CONTRACT.md).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(any(windows, target_os = "linux")))]
compile_error!("AudioBridge desktop supports Windows and Linux");

#[cfg_attr(target_os = "linux", path = "linux/audio/mod.rs")]
mod audio;
#[cfg_attr(target_os = "linux", path = "linux/autostart.rs")]
mod autostart;
#[cfg(windows)]
mod cable_install;
mod endpoints;
mod icon;
#[cfg_attr(target_os = "linux", path = "linux/instance.rs")]
mod instance;
#[cfg_attr(target_os = "linux", path = "linux/media.rs")]
mod media;
#[cfg_attr(target_os = "linux", path = "linux/paths.rs")]
mod paths;
#[cfg(windows)]
mod selfinstall;
mod service;
mod settings;
mod shared;
#[cfg_attr(target_os = "linux", path = "linux/tray.rs")]
mod tray;
mod ui;
#[cfg(target_os = "linux")]
mod ui_api;
#[cfg(target_os = "linux")]
#[path = "linux/ui_launch.rs"]
mod ui_launch;

use std::path::Path;
use std::process::ExitCode;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use audiobridge_core::pairing::PairingInfo;
use audiobridge_core::session::{Server, ServerConfig};
#[cfg(windows)]
use windows::core::{w, HSTRING};
#[cfg(windows)]
use windows::Win32::System::Console::{AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE};
#[cfg(windows)]
use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
#[cfg(windows)]
use windows::Win32::System::Threading::GetCurrentProcess;
#[cfg(windows)]
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

use crate::settings::Settings;
use crate::shared::shared;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    // SAFETY: process-wide setting before any window exists; failure (already set) is harmless.
    #[cfg(windows)]
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    #[cfg(target_os = "linux")]
    if args.first().is_some_and(|a| a == "ctl") {
        return ui_api::ctl::run(&args[1..]);
    }
    #[cfg(target_os = "linux")]
    if has("--quit") {
        return if instance::signal_quit() { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }
    let data_dir = paths::data_dir();
    if let Err(e) = std::fs::create_dir_all(&data_dir) {
        fatal(&format!("Не удалось создать папку {}: {e}", data_dir.display()));
        return ExitCode::FAILURE;
    }
    if has("--print-pairing") {
        return match print_pairing(&data_dir) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("error: {e:#}");
                ExitCode::FAILURE
            }
        };
    }
    let _log_guard = init_logging();
    install_panic_hook();
    #[cfg(windows)]
    if selfinstall::needed(&args) {
        match selfinstall::install_and_launch(&args, &data_dir) {
            Ok(()) => return ExitCode::SUCCESS,
            Err(e) => tracing::warn!("self-install failed, running in place: {e:#}"),
        }
    }
    let primary = match instance::acquire() {
        Ok(Some(p)) => p,
        Ok(None) => {
            // A plain launch brings the running window forward; autostart/background launches stay quiet.
            if !has("--background") {
                instance::signal_existing();
            }
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            fatal(&format!("Не удалось запустить AudioBridge: {e}"));
            return ExitCode::FAILURE;
        }
    };
    tracing::info!("AudioBridge {} starting (background={})", env!("CARGO_PKG_VERSION"), has("--background"));
    match run(primary, has("--background"), &data_dir) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("fatal: {e:#}");
            fatal(&format!("AudioBridge остановлен из-за ошибки:\n{e:#}"));
            ExitCode::FAILURE
        }
    }
}

fn run(primary: instance::Primary, background: bool, data_dir: &Path) -> Result<()> {
    let (settings, first_run) = Settings::load(data_dir);
    if first_run {
        settings.save(data_dir);
    }
    if settings.autostart {
        // Refresh on every start so the entry follows the exe if it moved.
        if let Err(e) = autostart::set(true) {
            tracing::warn!("autostart: {e:#}");
        }
    }

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("audiobridge-rt")
        .enable_all()
        .build()
        .context("tokio runtime")?;
    let (main_tx, main_rx) = mpsc::channel();
    let show_tray = settings.tray || cfg!(windows);
    let sh = shared::init(data_dir.to_path_buf(), paths::computer_name(), background, settings, main_tx);
    #[cfg(target_os = "linux")]
    if let Err(e) = ui_api::spawn(&rt) {
        tracing::error!(component = "ui-api", phase = "start", reason = %format!("{e:#}"));
    }
    let (window_tx, window_rx) = mpsc::channel();
    let supervisor = std::thread::Builder::new()
        .name("service-supervisor".into())
        .spawn(move || service::supervise(rt, main_rx, window_tx))
        .context("service supervisor thread")?;
    let tray = if show_tray { Some(tray::spawn().context("tray icon")?) } else { None };
    primary.listen_for_show(|| shared().show_window());
    primary.listen_for_quit(|| shared().request_exit());
    #[cfg(target_os = "linux")]
    exit_on_signals();

    if !background {
        open_window();
    }
    while !sh.is_exiting() {
        match window_rx.recv() {
            Ok(()) => open_window(),
            Err(_) => break,
        }
    }

    tracing::info!("shutting down");
    sh.request_exit();
    let _ = supervisor.join();
    if let Some(tray) = tray {
        tray.quit();
    }
    #[cfg(target_os = "linux")]
    ui_api::remove_socket();
    Ok(())
}

/// Linux with `audiobridge-ui` installed: starts it and returns. Otherwise runs the built-in window until it closes.
fn open_window() {
    #[cfg(target_os = "linux")]
    if ui_launch::launch() {
        shared().unregister_window();
        return;
    }
    ui::run_window();
    trim_working_set();
}

/// SIGTERM/SIGINT/SIGHUP (logout, `kill`, Ctrl+C) run the normal shutdown, so the PipeWire
/// nodes and the default-device changes are cleaned up like on "Выход".
#[cfg(target_os = "linux")]
fn exit_on_signals() {
    use std::os::unix::net::UnixDatagram;

    static WAKE: std::sync::OnceLock<UnixDatagram> = std::sync::OnceLock::new();
    extern "C" fn on_signal(_: libc_shim::c_int) {
        // Only async-signal-safe work here: a non-blocking send wakes the watcher thread.
        if let Some(w) = WAKE.get() {
            let _ = w.send(&[1]);
        }
    }
    let Ok((tx, rx)) = UnixDatagram::pair() else {
        tracing::warn!("signal handling unavailable");
        return;
    };
    let _ = tx.set_nonblocking(true);
    if WAKE.set(tx).is_err() {
        return;
    }
    for sig in [libc_shim::SIGTERM, libc_shim::SIGINT, libc_shim::SIGHUP] {
        // SAFETY: installs a handler that only performs an async-signal-safe send(2).
        unsafe {
            libc_shim::signal(sig, on_signal as *const () as libc_shim::sighandler_t);
        }
    }
    let spawned = std::thread::Builder::new().name("signals".into()).spawn(move || {
        let mut buf = [0u8; 1];
        if rx.recv(&mut buf).is_ok() {
            tracing::info!("termination signal received");
            shared().request_exit();
        }
    });
    if let Err(e) = spawned {
        tracing::warn!("signal thread: {e}");
    }
}

/// The two libc entry points the signal handling needs (std links libc already).
#[cfg(target_os = "linux")]
mod libc_shim {
    #![allow(non_camel_case_types)]
    pub type c_int = i32;
    pub type sighandler_t = usize;
    pub const SIGHUP: c_int = 1;
    pub const SIGINT: c_int = 2;
    pub const SIGTERM: c_int = 15;
    unsafe extern "C" {
        pub fn signal(signum: c_int, handler: sighandler_t) -> sighandler_t;
    }
}

/// `--print-pairing`: see the crate docs.
fn print_pairing(data_dir: &Path) -> Result<()> {
    attach_console();
    let uri = if instance::another_running() {
        let file = data_dir.join("pairing.txt");
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            match std::fs::read_to_string(&file) {
                Ok(s) if !s.trim().is_empty() => break s.trim().to_owned(),
                _ if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(200)),
                _ => anyhow::bail!("the running instance has not published {}", file.display()),
            }
        }
    } else {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
        rt.block_on(async {
            let server = Server::start(ServerConfig {
                data_dir: data_dir.to_path_buf(),
                pc_name: paths::computer_name(),
                app_version: env!("CARGO_PKG_VERSION").into(),
            })
            .await?;
            let mut rx = server.pairing();
            let got = tokio::time::timeout(Duration::from_secs(30), rx.wait_for(Option::is_some)).await;
            let uri = match got {
                Ok(Ok(p)) => p.as_ref().map(PairingInfo::to_uri),
                _ => None,
            };
            server.shutdown().await;
            uri.context("pairing info not available within 30 s")
        })?
    };
    println!("{uri}");
    Ok(())
}

/// Release builds are GUI-subsystem: attach to the parent console only if stdout isn't redirected.
#[cfg(windows)]
fn attach_console() {
    // SAFETY: plain console API calls.
    unsafe {
        let has_stdout = GetStdHandle(STD_OUTPUT_HANDLE).is_ok_and(|h| !h.is_invalid() && !h.0.is_null());
        if !has_stdout {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

/// Linux processes always have their parent's stdout.
#[cfg(target_os = "linux")]
fn attach_console() {}

fn init_logging() -> Option<tracing_appender::non_blocking::WorkerGuard> {
    use tracing_subscriber::filter::Targets;
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;
    use tracing_subscriber::Layer;

    let filter = std::env::var("AUDIOBRIDGE_LOG")
        .ok()
        .and_then(|s| s.parse::<Targets>().ok())
        .unwrap_or_else(|| {
            Targets::new()
                .with_default(tracing::Level::WARN)
                .with_target("AudioBridge", tracing::Level::INFO)
                .with_target("audiobridge_core", tracing::Level::INFO)
        });
    let dir = paths::log_dir();
    let _ = std::fs::create_dir_all(&dir);
    let appender = tracing_appender::rolling::Builder::new()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix("audiobridge")
        .filename_suffix("log")
        .max_log_files(7)
        .build(&dir)
        .ok()?;
    let (writer, guard) = tracing_appender::non_blocking(appender);
    let file_layer = tracing_subscriber::fmt::layer().with_writer(writer).with_ansi(false).with_filter(filter.clone());
    let console_layer = cfg!(debug_assertions)
        .then(|| tracing_subscriber::fmt::layer().with_writer(std::io::stderr).with_filter(filter));
    tracing_subscriber::registry().with(file_layer).with(console_layer).try_init().ok()?;
    Some(guard)
}

fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!("panic: {info}");
        default(info);
    }));
}

/// Return memory touched by the (now destroyed) window to the OS.
#[cfg(windows)]
fn trim_working_set() {
    // SAFETY: pseudo-handle of the current process.
    unsafe {
        let _ = K32EmptyWorkingSet(GetCurrentProcess());
    }
}

/// glibc returns freed pages on its own; nothing to force.
#[cfg(target_os = "linux")]
fn trim_working_set() {}

#[cfg(windows)]
fn fatal(text: &str) {
    // SAFETY: modal message box with valid strings.
    unsafe {
        MessageBoxW(None, &HSTRING::from(text), w!("AudioBridge"), MB_OK | MB_ICONERROR);
    }
}

/// stderr plus a desktop notification (started from the launcher there is no terminal).
#[cfg(target_os = "linux")]
fn fatal(text: &str) {
    eprintln!("AudioBridge: {text}");
    let _ = std::process::Command::new("notify-send")
        .args(["--app-name=AudioBridge", "--urgency=critical", "AudioBridge", text])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}
