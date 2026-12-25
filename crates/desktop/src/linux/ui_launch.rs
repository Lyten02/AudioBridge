//! The separate window `audiobridge-ui`: started instead of the built-in one when it is installed.

use std::path::PathBuf;
use std::process::{Command, Stdio};

const PROGRAM: &str = "audiobridge-ui";

/// Next to this executable, else in `~/.local/bin`.
fn find() -> Option<PathBuf> {
    let beside = std::env::current_exe().ok().and_then(|exe| exe.parent().map(|dir| dir.join(PROGRAM)));
    let local = std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/bin").join(PROGRAM));
    [beside, local].into_iter().flatten().find(|p| p.is_file())
}

/// Starts the window (a second start only brings it forward: it is single-instance itself). `false` if it is
/// not installed or does not start; the caller then opens the built-in window.
pub fn launch() -> bool {
    let Some(program) = find() else { return false };
    let child = Command::new(&program).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(e) => {
            tracing::warn!(component = "ui-launch", phase = "start", program = %program.display(), reason = %e);
            return false;
        }
    };
    tracing::info!(component = "ui-launch", phase = "started", program = %program.display());
    // Reaps it; it may outlive the service.
    let waited = std::thread::Builder::new().name("ui-wait".into()).spawn(move || match child.wait() {
        Ok(status) if status.success() => {}
        Ok(status) => tracing::warn!(component = "ui-launch", phase = "exited", %status),
        Err(e) => tracing::warn!(component = "ui-launch", phase = "wait", reason = %e),
    });
    if let Err(e) = waited {
        tracing::warn!(component = "ui-launch", phase = "wait", reason = %e);
    }
    true
}
