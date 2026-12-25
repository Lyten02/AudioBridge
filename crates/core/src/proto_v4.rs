//! Additions of protocol v4: who the peer is, and the controls v3 did not carry. They travel in their own
//! messages, so every v3 frame stays byte for byte the same and is still used on a v3 link.

use anyhow::{bail, Context, Result};
use iroh::EndpointId;

use crate::proto::Reader;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Linux,
    Windows,
    Android,
}

impl Os {
    /// The system this build runs on; `None` for one the protocol has no code for.
    pub const fn current() -> Option<Os> {
        if cfg!(target_os = "android") {
            Some(Os::Android)
        } else if cfg!(target_os = "linux") {
            Some(Os::Linux)
        } else if cfg!(windows) {
            Some(Os::Windows)
        } else {
            None
        }
    }
}

/// What a peer says about itself right after the handshake.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PeerInfo {
    /// `None` for a system this version does not know.
    pub os: Option<Os>,
    pub app_version: String,
}

/// PC-side controls beyond [`crate::proto::PcControls`]. `None` = this PC has no such setting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PcExtra {
    /// The PC's own speakers stay silent while its audio goes to the phone (Linux).
    pub phone_only: Option<bool>,
    pub autostart: Option<bool>,
}

/// What two or three taps on the headphones do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TapAction {
    PlayPause,
    Next,
    Previous,
    VolumeUp,
    VolumeDown,
    Nothing,
}

impl TapAction {
    pub const ALL: [TapAction; 6] = [
        TapAction::PlayPause,
        TapAction::Next,
        TapAction::Previous,
        TapAction::VolumeUp,
        TapAction::VolumeDown,
        TapAction::Nothing,
    ];

    fn code(self) -> u8 {
        self as u8
    }

    fn from_code(code: u8) -> Option<TapAction> {
        Self::ALL.into_iter().find(|a| a.code() == code)
    }
}

/// Headphone buttons of the phone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeadsetControls {
    pub enabled: bool,
    /// Single-earbud mode.
    pub single: bool,
    pub double: TapAction,
    pub triple: TapAction,
    /// The PC to control; `None` = automatic.
    pub target: Option<EndpointId>,
}

impl Default for HeadsetControls {
    fn default() -> Self {
        HeadsetControls {
            enabled: true,
            single: false,
            double: TapAction::PlayPause,
            triple: TapAction::Next,
            target: None,
        }
    }
}

/// Phone-side controls beyond [`crate::proto::PhoneControls`], as one PC sees them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhoneExtra {
    /// This PC's sound is muted on the phone.
    pub muted: bool,
    pub headset: HeadsetControls,
}

/// Wire value of an absent switch.
const ABSENT: u8 = 0xFF;

/// `os (0 unknown) | app version`.
pub(crate) fn put_info(out: &mut Vec<u8>, info: &PeerInfo) {
    out.push(match info.os {
        None => 0,
        Some(Os::Linux) => 1,
        Some(Os::Windows) => 2,
        Some(Os::Android) => 3,
    });
    crate::proto::put_str(out, &info.app_version);
}

/// `phone_only | autostart` (0, 1 or 0xFF absent).
pub(crate) fn put_pc_extra(out: &mut Vec<u8>, extra: &PcExtra) {
    for flag in [extra.phone_only, extra.autostart] {
        out.push(flag.map_or(ABSENT, u8::from));
    }
}

/// `enabled | single | double | triple | has target | target (32 bytes)`.
pub(crate) fn put_headset(out: &mut Vec<u8>, h: &HeadsetControls) {
    out.extend_from_slice(&[h.enabled as u8, h.single as u8, h.double.code(), h.triple.code()]);
    out.push(h.target.is_some() as u8);
    if let Some(id) = &h.target {
        out.extend_from_slice(id.as_bytes());
    }
}

/// `muted | headset`.
pub(crate) fn put_phone_extra(out: &mut Vec<u8>, extra: &PhoneExtra) {
    out.push(extra.muted as u8);
    put_headset(out, &extra.headset);
}

impl Reader<'_> {
    pub(crate) fn info(&mut self) -> Result<PeerInfo> {
        let os = match self.u8()? {
            1 => Some(Os::Linux),
            2 => Some(Os::Windows),
            3 => Some(Os::Android),
            _ => None,
        };
        Ok(PeerInfo { os, app_version: self.string()? })
    }

    pub(crate) fn pc_extra(&mut self) -> Result<PcExtra> {
        Ok(PcExtra { phone_only: self.opt_bool()?, autostart: self.opt_bool()? })
    }

    pub(crate) fn headset(&mut self) -> Result<HeadsetControls> {
        Ok(HeadsetControls {
            enabled: self.bool()?,
            single: self.bool()?,
            double: self.tap_action()?,
            triple: self.tap_action()?,
            target: match self.bool()? {
                true => Some(EndpointId::from_bytes(&self.array()?).context("bad target PC id")?),
                false => None,
            },
        })
    }

    pub(crate) fn phone_extra(&mut self) -> Result<PhoneExtra> {
        Ok(PhoneExtra { muted: self.bool()?, headset: self.headset()? })
    }

    fn opt_bool(&mut self) -> Result<Option<bool>> {
        match self.u8()? {
            0 => Ok(Some(false)),
            1 => Ok(Some(true)),
            ABSENT => Ok(None),
            v => bail!("bad optional bool {v}"),
        }
    }

    fn tap_action(&mut self) -> Result<TapAction> {
        TapAction::from_code(self.u8()?).context("unknown tap action")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::{ControlMsg, PcRequest, PhoneRequest, MIN_PROTOCOL_VERSION, PROTOCOL_VERSION};

    fn messages() -> Vec<ControlMsg> {
        let target = iroh::SecretKey::from_bytes(&[7; 32]).public();
        let headset = HeadsetControls {
            enabled: false,
            single: true,
            double: TapAction::VolumeUp,
            triple: TapAction::Nothing,
            target: Some(target),
        };
        vec![
            ControlMsg::Info(PeerInfo { os: Os::current(), app_version: "0.5.0".into() }),
            ControlMsg::Info(PeerInfo::default()),
            ControlMsg::PcExtra(PcExtra { phone_only: None, autostart: Some(true) }),
            ControlMsg::PhoneExtra(PhoneExtra { muted: true, headset }),
            ControlMsg::PhoneExtra(PhoneExtra::default()),
            ControlMsg::SetPc(PcRequest::PhoneOnly(true)),
            ControlMsg::SetPc(PcRequest::Autostart(false)),
            ControlMsg::SetPhone(PhoneRequest::Muted(true)),
            ControlMsg::SetPhone(PhoneRequest::Headset(headset)),
        ]
    }

    #[test]
    fn v4_messages_round_trip_and_are_refused_on_a_v3_link() {
        for msg in messages() {
            let frame = msg.encode();
            let body = &frame[2..];
            assert_eq!(ControlMsg::decode(PROTOCOL_VERSION, body).unwrap(), msg);
            assert!(ControlMsg::decode(PROTOCOL_VERSION, &body[..body.len() - 1]).is_err(), "truncated {msg:?}");
            assert!(ControlMsg::decode(MIN_PROTOCOL_VERSION, body).is_err(), "{msg:?} must not exist in v3");
            assert_eq!(msg.min_version(), PROTOCOL_VERSION);
        }
    }

    #[test]
    fn tap_action_codes_are_stable() {
        for (code, action) in TapAction::ALL.into_iter().enumerate() {
            assert_eq!(usize::from(action.code()), code);
        }
        assert!(TapAction::from_code(6).is_none());
    }
}
