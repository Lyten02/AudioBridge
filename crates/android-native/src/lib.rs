//! `libaudiobridge.so`: JNI bridge between the Kotlin app (`app.audiobridge.NativeBridge`) and
//! `audiobridge-core`, plus AAudio playback/capture.
//!
//! `controls`, `peers`, `policy`, `status`, `ui_command` and `ui_state` are pure and host-testable; everything touching
//! JNI/AAudio is
//! Android-only.

pub mod controls;
pub mod peers;
pub mod policy;
pub mod status;
pub mod ui_command;
pub mod ui_state;

#[cfg(target_os = "android")]
mod android;
