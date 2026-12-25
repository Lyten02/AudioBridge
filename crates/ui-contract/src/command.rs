//! UI -> service requests: parsing and validation. Applying them is the service's job.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::event::Fault;
use crate::state::{Headset, Kind};
use crate::MAX_LINE;

/// `target` value that means "this device".
pub const SELF_TARGET: &str = "self";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub id: String,
    #[serde(flatten)]
    pub command: Command,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "camelCase")]
pub enum Command {
    Set { target: String, key: String, value: Value },
    /// This device's own global switch.
    Service { on: bool },
    Media { target: String, action: MediaAction },
    /// PC only.
    Pairing,
    /// Phone only, as are `Wake`, `Setup` and `Scan`.
    Unpair { target: String },
    Wake,
    Setup { step: SetupStep },
    Scan,
    /// PC only.
    Quit,
    /// A command of a newer UI.
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MediaAction {
    Play,
    Pause,
    PlayPause,
    Next,
    Previous,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SetupStep {
    Notifications,
    Microphone,
    Battery,
    Autostart,
}

/// Parses one line. On failure returns the request id for the answer (empty if there is none) and the reason.
pub fn parse_request(line: &str) -> Result<Request, (String, Fault)> {
    if line.len() > MAX_LINE {
        return Err((String::new(), Fault::invalid("request is longer than 64 KiB")));
    }
    let value: Value =
        serde_json::from_str(line).map_err(|e| (String::new(), Fault::invalid(format!("not JSON: {e}"))))?;
    let id = value.get("id").and_then(Value::as_str).unwrap_or_default().to_owned();
    let request: Request = serde_json::from_value(value).map_err(|e| (id, Fault::invalid(e.to_string())))?;
    if request.command == Command::Unknown {
        return Err((request.id, Fault::unsupported("unknown command")));
    }
    Ok(request)
}

/// A validated `set` for a device of a known kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Setting {
    Audio(bool),
    Mic(bool),
    MicDefault(bool),
    Volume(u8),
    Muted(bool),
    PhoneOnly(bool),
    Autostart(bool),
    MutedPcs(Vec<String>),
    Headset(Headset),
}

impl Setting {
    pub fn parse(kind: Kind, key: &str, value: &Value) -> Result<Self, Fault> {
        let flag = || value.as_bool().ok_or_else(|| Fault::invalid(format!("{key}: expected true or false")));
        match (kind, key) {
            (_, "mic") => flag().map(Setting::Mic),
            (_, "muted") => flag().map(Setting::Muted),
            (_, "volume") => value
                .as_u64()
                .filter(|v| *v <= 100)
                .map(|v| Setting::Volume(v as u8))
                .ok_or_else(|| Fault::invalid("volume: expected an integer 0..100")),
            (Kind::Pc, "audio") => flag().map(Setting::Audio),
            (Kind::Pc, "micDefault") => flag().map(Setting::MicDefault),
            (Kind::Pc, "phoneOnly") => flag().map(Setting::PhoneOnly),
            (Kind::Pc, "autostart") => flag().map(Setting::Autostart),
            (Kind::Phone, "mutedPcs") => Vec::deserialize(value)
                .map(Setting::MutedPcs)
                .map_err(|_| Fault::invalid("mutedPcs: expected a list of PC ids")),
            (Kind::Phone, "headset") => {
                Headset::deserialize(value).map(Setting::Headset).map_err(|e| Fault::invalid(format!("headset: {e}")))
            }
            _ => Err(Fault::unsupported(format!("no setting {key:?} on this device"))),
        }
    }

    pub fn key(&self) -> &'static str {
        match self {
            Setting::Audio(_) => "audio",
            Setting::Mic(_) => "mic",
            Setting::MicDefault(_) => "micDefault",
            Setting::Volume(_) => "volume",
            Setting::Muted(_) => "muted",
            Setting::PhoneOnly(_) => "phoneOnly",
            Setting::Autostart(_) => "autostart",
            Setting::MutedPcs(_) => "mutedPcs",
            Setting::Headset(_) => "headset",
        }
    }
}
