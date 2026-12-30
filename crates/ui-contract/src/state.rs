//! The `state` snapshot. Every key is always present except the entries of `settings`, where a missing key
//! means "unknown or not applicable".

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Pc,
    Phone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Os {
    Linux,
    Windows,
    Android,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct State {
    /// This device's own global switch.
    pub service: bool,
    #[serde(rename = "self")]
    pub this: Device,
    /// PC: 0..1 phone; phone: every paired PC.
    pub peers: Vec<Device>,
    pub streams: Streams,
    pub media: Option<Media>,
    /// Phone only: steps still missing. Always empty on a PC.
    pub setup: Vec<crate::SetupStep>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    /// `None` for a peer whose system is not known (yet).
    pub os: Option<Os>,
    /// App version; `None` while unknown.
    pub app: Option<String>,
    /// `None` for `self`.
    pub link: Option<Link>,
    /// Setting keys that a `set` to this device can change right now.
    pub caps: Vec<String>,
    pub settings: Settings,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    pub state: LinkState,
    pub path: Option<LinkPath>,
    pub ping_ms: Option<u32>,
    pub buffer_ms: Option<u32>,
    pub kbps: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LinkState {
    Connected,
    Connecting,
    Offline,
    Dormant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LinkPath {
    Lan,
    Tailscale,
    Direct,
    Relay,
}

/// Settings of either kind of device; only known keys are written.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Settings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mic: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mic_default: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub muted: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone_only: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub autostart: Option<bool>,
    /// Phone, `self` only: ids of the paired PCs whose sound is muted on this phone. A PC sees its own entry as
    /// the phone's `muted`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub muted_pcs: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub headset: Option<Headset>,
    /// Read-only, phone: the microphone permission is granted and capture can start.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mic_ready: Option<bool>,
    /// Phone only: automatic shutdown until power returns.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub battery_paused: Option<bool>,
}

/// Headphone buttons of the phone. `set` always carries the whole object.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Headset {
    pub enabled: bool,
    /// Single-earbud mode.
    pub single: bool,
    pub double: TapAction,
    pub triple: TapAction,
    /// Id of the PC to control; `None` = automatic.
    #[serde(default)]
    pub target: Option<String>,
}

/// The names are the persisted `TapAction.pref` values of the Android app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TapAction {
    PlayPause,
    Next,
    Previous,
    VolumeUp,
    VolumeDown,
    #[serde(rename = "none")]
    Nothing,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Streams {
    pub pc_audio: PcAudioStream,
    pub mic: MicStream,
}

/// Sound PC -> phone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PcAudioStream {
    pub state: PcAudioState,
    /// 0.0..=1.0, two decimals; 0 unless `playing`.
    pub level: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PcAudioState {
    Off,
    Idle,
    Playing,
    Blocked,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MicStream {
    pub state: MicState,
    /// Set only when `state` is `blocked`.
    pub reason: Option<MicReason>,
    /// Apps recording the virtual mic; may be empty while the mic is live.
    pub used_by: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MicState {
    Off,
    Waiting,
    Live,
    Blocked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MicReason {
    PhoneApp,
    Permission,
    NoCable,
    Offline,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Media {
    pub playing: bool,
    pub app: String,
    pub title: String,
    pub artist: String,
    /// Id of the PC that plays.
    pub peer: String,
}
