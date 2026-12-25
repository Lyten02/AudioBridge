//! Mapping between the contract and core types, shared by the PC service and the Android library: both must
//! show the same peer the same way and send the same request for the same `set`.

use audiobridge_core::session as core;

use crate::*;

pub fn os(os: core::Os) -> Os {
    match os {
        core::Os::Linux => Os::Linux,
        core::Os::Windows => Os::Windows,
        core::Os::Android => Os::Android,
    }
}

impl Link {
    pub fn without_stats(state: LinkState) -> Self {
        Link { state, path: None, ping_ms: None, buffer_ms: None, kbps: None }
    }

    /// `received` is the stream this device plays: only it has a buffer here.
    pub fn connected(s: &core::Status, received: &core::StreamStats) -> Self {
        let whole = |v: f32| v.is_finite().then(|| v.max(0.0).round() as u32);
        let kbps: f32 = [&s.pc_audio, &s.mic].iter().filter(|x| x.active).map(|x| x.kbps).sum();
        Link {
            state: LinkState::Connected,
            path: s.path.map(|p| match p {
                core::PathKind::Lan => LinkPath::Lan,
                core::PathKind::Tailscale => LinkPath::Tailscale,
                core::PathKind::Direct => LinkPath::Direct,
                core::PathKind::Relay => LinkPath::Relay,
            }),
            ping_ms: s.rtt_ms.and_then(whole),
            buffer_ms: received.active.then(|| whole(received.buffer_ms)).flatten(),
            kbps: (s.pc_audio.active || s.mic.active).then(|| whole(kbps)).flatten(),
        }
    }
}

impl Settings {
    /// `extra` is empty for a v3 PC, so its new keys are absent.
    pub fn of_pc(pc: &core::PcControls, extra: &core::PcExtra) -> Self {
        Settings {
            audio: Some(pc.audio),
            mic: Some(pc.mic),
            mic_default: Some(pc.mic_default),
            volume: pc.volume.map(|v| v.level),
            muted: pc.volume.map(|v| v.muted),
            phone_only: extra.phone_only,
            autostart: extra.autostart,
            ..Settings::default()
        }
    }

    /// The phone as the connected PC sees it; `extra` is `None` for a v3 phone.
    pub fn of_phone(phone: &core::PhoneControls, extra: Option<&core::PhoneExtra>) -> Self {
        Settings {
            mic: Some(phone.mic),
            volume: phone.volume,
            muted: extra.map(|e| e.muted),
            headset: extra.map(|e| (&e.headset).into()),
            mic_ready: Some(phone.mic_ready),
            ..Settings::default()
        }
    }

    /// Keys with a value that `set` can change.
    pub fn settable(&self) -> Vec<String> {
        [
            ("audio", self.audio.is_some()),
            ("mic", self.mic.is_some()),
            ("micDefault", self.mic_default.is_some()),
            ("volume", self.volume.is_some()),
            ("muted", self.muted.is_some()),
            ("phoneOnly", self.phone_only.is_some()),
            ("autostart", self.autostart.is_some()),
            ("mutedPcs", self.muted_pcs.is_some()),
            ("headset", self.headset.is_some()),
        ]
        .into_iter()
        .filter(|(_, known)| *known)
        .map(|(key, _)| key.to_owned())
        .collect()
    }
}

impl Device {
    /// Checks and parses a `set` for this device: the kind knows the key, and the key can be changed now.
    pub fn setting(&self, key: &str, value: &serde_json::Value) -> Result<Setting, Fault> {
        if self.link.as_ref().is_some_and(|l| l.state != LinkState::Connected) {
            return Err(Fault::offline("the device is not connected"));
        }
        let setting = Setting::parse(self.kind, key, value)?;
        if !self.caps.iter().any(|c| c == key) {
            return Err(Fault::unsupported(format!("{key} cannot be changed on this device now")));
        }
        Ok(setting)
    }
}

impl Setting {
    /// `None` for a phone setting ([`Setting::parse`] never gives one for a PC).
    pub fn pc_request(&self) -> Option<core::PcRequest> {
        Some(match *self {
            Setting::Audio(on) => core::PcRequest::Audio(on),
            Setting::Mic(on) => core::PcRequest::Mic(on),
            Setting::MicDefault(on) => core::PcRequest::MicDefault(on),
            Setting::Volume(level) => core::PcRequest::Volume(level),
            Setting::Muted(muted) => core::PcRequest::Mute(muted),
            Setting::PhoneOnly(on) => core::PcRequest::PhoneOnly(on),
            Setting::Autostart(on) => core::PcRequest::Autostart(on),
            Setting::MutedPcs(_) | Setting::Headset(_) => return None,
        })
    }

    /// What a PC sends to its phone; an error for a setting only the phone itself changes.
    pub fn phone_request(&self) -> Result<core::PhoneRequest, Fault> {
        Ok(match self {
            Setting::Mic(on) => core::PhoneRequest::Mic(*on),
            Setting::Volume(level) => core::PhoneRequest::Volume(*level),
            Setting::Muted(muted) => core::PhoneRequest::Muted(*muted),
            Setting::Headset(headset) => core::PhoneRequest::Headset(headset.try_into()?),
            other => return Err(Fault::unsupported(format!("{} cannot be changed remotely", other.key()))),
        })
    }
}

impl From<MediaAction> for core::MediaCommand {
    fn from(action: MediaAction) -> Self {
        match action {
            MediaAction::Play => core::MediaCommand::Play,
            MediaAction::Pause => core::MediaCommand::Pause,
            MediaAction::PlayPause => core::MediaCommand::PlayPause,
            MediaAction::Next => core::MediaCommand::Next,
            MediaAction::Previous => core::MediaCommand::Previous,
        }
    }
}

impl Media {
    /// `None` without a media session.
    pub fn of(media: &core::PcMedia, peer: &str) -> Option<Self> {
        (media.playback != core::Playback::None).then(|| Media {
            playing: media.playback == core::Playback::Playing,
            app: media.app.clone(),
            title: media.title.clone(),
            artist: media.artist.clone(),
            peer: peer.to_owned(),
        })
    }
}

impl PcAudioStream {
    /// `level` counts only while playing; two decimals keep idle noise from looking like a change.
    pub fn new(state: PcAudioState, level: f32) -> Self {
        let level = if state == PcAudioState::Playing { (level * 100.0).round() / 100.0 } else { 0.0 };
        PcAudioStream { state, level }
    }
}

impl From<&core::HeadsetControls> for Headset {
    fn from(h: &core::HeadsetControls) -> Self {
        let tap = |a| match a {
            core::TapAction::PlayPause => TapAction::PlayPause,
            core::TapAction::Next => TapAction::Next,
            core::TapAction::Previous => TapAction::Previous,
            core::TapAction::VolumeUp => TapAction::VolumeUp,
            core::TapAction::VolumeDown => TapAction::VolumeDown,
            core::TapAction::Nothing => TapAction::Nothing,
        };
        Headset {
            enabled: h.enabled,
            single: h.single,
            double: tap(h.double),
            triple: tap(h.triple),
            target: h.target.map(|id| id.to_string()),
        }
    }
}

impl TryFrom<&Headset> for core::HeadsetControls {
    type Error = Fault;

    fn try_from(h: &Headset) -> Result<Self, Fault> {
        let tap = |a| match a {
            TapAction::PlayPause => core::TapAction::PlayPause,
            TapAction::Next => core::TapAction::Next,
            TapAction::Previous => core::TapAction::Previous,
            TapAction::VolumeUp => core::TapAction::VolumeUp,
            TapAction::VolumeDown => core::TapAction::VolumeDown,
            TapAction::Nothing => core::TapAction::Nothing,
        };
        let target = match &h.target {
            None => None,
            Some(id) => Some(id.parse().map_err(|_| Fault::invalid("headset.target: not a device id"))?),
        };
        Ok(core::HeadsetControls {
            enabled: h.enabled,
            single: h.single,
            double: tap(h.double),
            triple: tap(h.triple),
            target,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headset_survives_the_wire_types() {
        let headset = Headset {
            enabled: false,
            single: true,
            double: TapAction::VolumeDown,
            triple: TapAction::Nothing,
            target: Some("ae58ff8833241ac82d6ff7611046ed67b5072d142c588d0063e942d9a75502b6".into()),
        };
        let core = core::HeadsetControls::try_from(&headset).unwrap();
        assert_eq!(Headset::from(&core), headset);
        let bad = Headset { target: Some("lyten-pc".into()), ..headset };
        assert_eq!(core::HeadsetControls::try_from(&bad).unwrap_err().code, ErrorCode::Invalid);
    }

    #[test]
    fn an_old_peer_offers_only_what_it_knows() {
        let phone = core::PhoneControls { mic: true, mic_ready: true, volume: Some(5) };
        assert_eq!(Settings::of_phone(&phone, None).settable(), ["mic", "volume"]);
        assert_eq!(
            Settings::of_phone(&phone, Some(&core::PhoneExtra::default())).settable(),
            ["mic", "volume", "muted", "headset"]
        );
        let pc = core::PcControls { volume: None, ..Default::default() };
        assert_eq!(Settings::of_pc(&pc, &core::PcExtra::default()).settable(), ["audio", "mic", "micDefault"]);
    }
}
