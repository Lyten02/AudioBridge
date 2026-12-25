//! UI contract v1 (docs/UI-CONTRACT.md): the JSON every window, panel and CLI exchanges with the service.
//! Pure types, command parsing, validation and the mapping from core types; no I/O. Shared by the PC service and the
//! Android library.

mod command;
mod convert;
mod event;
mod state;

pub use command::{parse_request, Command, MediaAction, Request, Setting, SetupStep, SELF_TARGET};
pub use convert::os;
pub use event::{ErrorCode, Event, Fault};
pub use state::{
    Device, Headset, Kind, Link, LinkPath, LinkState, Media, MicReason, MicState, MicStream, Os, PcAudioState,
    PcAudioStream, Settings, State, Streams, TapAction,
};

/// `hello.api`: bumped only for incompatible changes. New optional fields do not bump it.
pub const API: u32 = 1;
/// Longest accepted or produced JSON line, bytes (without the newline).
pub const MAX_LINE: usize = 64 * 1024;
