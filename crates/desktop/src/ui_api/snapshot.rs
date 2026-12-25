//! Builds the contract `State` of this PC. `build` is pure; `current` feeds it from `Shared`.

use audiobridge_core::session::{ConnState, PcControls, Status};
use audiobridge_ui_contract::{
    os, Device, Kind, Link, LinkState, Media, MicReason, MicState, MicStream, Os, PcAudioState, PcAudioStream, State,
    Streams,
};

use crate::endpoints::DeviceSummary;
use crate::settings::Settings;
use crate::shared::shared;

pub struct Facts {
    pub id: String,
    pub name: String,
    pub app: String,
    pub settings: Settings,
    pub status: Status,
    pub devices: DeviceSummary,
    pub mic_users: Vec<String>,
    /// Peak of the sent sound, 0..=1.
    pub level: f32,
}

pub fn current(level: f32) -> State {
    let sh = shared();
    build(Facts {
        id: sh.device_id(),
        name: sh.pc_name.clone(),
        app: super::APP.to_owned(),
        settings: sh.settings(),
        status: sh.status(),
        devices: sh.devices(),
        mic_users: sh.mic_users(),
        level,
    })
}

pub fn build(f: Facts) -> State {
    let service = f.settings.service_enabled;
    let peers: Vec<Device> = phone(&f).into_iter().collect();
    let streams = Streams { pc_audio: PcAudioStream::new(pc_audio(&f), f.level), mic: mic(&f) };
    let controls = PcControls {
        audio: f.settings.pc_audio_enabled,
        mic: f.settings.mic_enabled,
        // Switching off restores the user's recording device.
        mic_default: service && f.devices.default_capture_is_cable,
        volume: f.status.pc.volume,
    };
    let settings = audiobridge_ui_contract::Settings::of_pc(&controls, &f.settings.pc_extra());
    let mut caps = settings.settable();
    if !service || f.devices.cable_capture_id.is_none() {
        caps.retain(|key| key != "micDefault");
    }
    State {
        service,
        media: Media::of(&f.status.media, &f.id),
        this: Device {
            id: f.id,
            name: f.name,
            kind: Kind::Pc,
            os: Some(Os::Linux),
            app: Some(f.app),
            link: None,
            caps,
            settings,
        },
        peers,
        streams,
        setup: Vec::new(),
    }
}

fn connected(f: &Facts) -> bool {
    f.status.state == ConnState::Connected && f.status.phone.is_some()
}

/// The connected phone, or the last one as offline.
fn phone(f: &Facts) -> Option<Device> {
    let s = &f.status;
    if let (true, Some(id), Some(controls)) = (connected(f), &s.peer_id, &s.phone) {
        let settings = audiobridge_ui_contract::Settings::of_phone(controls, s.phone_extra.as_ref());
        return Some(Device {
            id: id.clone(),
            name: s.peer_name.clone().unwrap_or_default(),
            kind: Kind::Phone,
            os: s.peer_info.as_ref().and_then(|i| i.os).map(os),
            app: s.peer_info.as_ref().map(|i| i.app_version.clone()),
            link: Some(Link::connected(s, &s.mic)),
            caps: settings.settable(),
            settings,
        });
    }
    let last = f.settings.last_phone.as_ref()?;
    Some(Device {
        id: last.id.clone(),
        name: last.name.clone(),
        kind: Kind::Phone,
        os: None,
        app: None,
        link: Some(Link::without_stats(LinkState::Offline)),
        caps: Vec::new(),
        settings: Default::default(),
    })
}

fn pc_audio(f: &Facts) -> PcAudioState {
    let muted = connected(f) && f.status.phone_extra.is_some_and(|e| e.muted);
    if !f.settings.service_enabled || !f.settings.pc_audio_enabled || muted {
        PcAudioState::Off
    } else if !connected(f) {
        PcAudioState::Idle
    } else if f.devices.default_render_id.is_none() || f.devices.default_is_cable {
        PcAudioState::Blocked
    } else if f.status.pc_audio.active {
        PcAudioState::Playing
    } else {
        PcAudioState::Idle
    }
}

fn mic(f: &Facts) -> MicStream {
    let phone = f.status.phone.filter(|_| connected(f));
    let (state, reason) = if !f.settings.service_enabled || !f.settings.mic_enabled {
        (MicState::Off, None)
    } else if f.devices.cable_capture_id.is_none() {
        (MicState::Blocked, Some(MicReason::NoCable))
    } else {
        match phone {
            None => (MicState::Blocked, Some(MicReason::Offline)),
            Some(p) if !p.mic => (MicState::Off, None),
            // The phone does not say whether the permission or the background limit is in the way: both are
            // solved by opening the app there.
            Some(p) if !p.mic_ready => (MicState::Blocked, Some(MicReason::PhoneApp)),
            Some(_) if f.status.mic.active => (MicState::Live, None),
            Some(_) => (MicState::Waiting, None),
        }
    };
    MicStream { state, reason, used_by: f.mic_users.clone() }
}

#[cfg(test)]
mod tests {
    use audiobridge_core::session::{
        PathKind, PcMedia, PeerInfo, PhoneControls, PhoneExtra, Playback, StreamStats, Volume,
    };
    use audiobridge_ui_contract::Event;

    use super::*;
    use crate::settings::LastPhone;

    const PC: &str = "7c1f0e6ad2b94c3f8e5a61d0b7f2934c5e8d1a06f3b2c7d9e4f50a1b6c8d2e3f";
    const PHONE: &str = "3e5d7c9b1a2f4e6d8c0b9a7f5e3d1c2b4a6f8e0d9c7b5a3f1e2d4c6b8a0f9e7d";

    fn sample(name: &str) -> State {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ui-contract/").to_owned() + name;
        match serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap() {
            Event::State(state) => *state,
            other => panic!("{other:?}"),
        }
    }

    fn no_phone() -> Facts {
        let settings = Settings::default();
        let mut status = crate::shared::stopped_status(&settings);
        status.state = ConnState::WaitingForPeer;
        status.pc.volume = Some(Volume { level: 45, muted: false });
        Facts {
            id: PC.into(),
            name: "lyten-pc".into(),
            app: "0.5.0".into(),
            settings,
            status,
            devices: DeviceSummary {
                default_render_id: Some("speakers".into()),
                cable_capture_id: Some("audiobridge_mic".into()),
                ..Default::default()
            },
            mic_users: Vec::new(),
            level: 0.0,
        }
    }

    fn with_phone() -> Facts {
        let mut f = no_phone();
        f.settings.local_mute = true;
        f.devices.default_capture_is_cable = true;
        f.mic_users = vec!["Discord".into()];
        f.level = 0.4219;
        let active = |buffer_ms, kbps| StreamStats { active: true, buffer_ms, kbps, ..Default::default() };
        f.status = Status {
            state: ConnState::Connected,
            peer_id: Some(PHONE.into()),
            peer_name: Some("POCO F5".into()),
            peer_info: Some(PeerInfo { os: Some(audiobridge_core::session::Os::Android), app_version: "0.5.0".into() }),
            path: Some(PathKind::Lan),
            rtt_ms: Some(6.2),
            pc_audio: active(0.0, 160.0),
            mic: active(48.7, 40.0),
            phone: Some(PhoneControls { mic: true, mic_ready: true, volume: Some(60) }),
            phone_extra: Some(PhoneExtra::default()),
            media: PcMedia {
                playback: Playback::Playing,
                app: "Spotify".into(),
                title: "Nightcall".into(),
                artist: "Kavinsky".into(),
            },
            ..f.status
        };
        f
    }

    #[test]
    fn reproduces_the_published_samples() {
        assert_eq!(build(no_phone()), sample("state-pc-no-phone.json"));
        assert_eq!(build(with_phone()), sample("state-pc-phone.json"));
    }

    #[test]
    fn a_gone_phone_stays_as_offline_without_caps() {
        let mut f = no_phone();
        f.settings.last_phone = Some(LastPhone { id: PHONE.into(), name: "POCO F5".into() });
        let state = build(f);
        let phone = &state.peers[0];
        assert_eq!((phone.id.as_str(), phone.link.as_ref().unwrap().state), (PHONE, LinkState::Offline));
        assert!(phone.caps.is_empty());
        assert!(phone.setting("volume", &5.into()).is_err());
    }

    #[test]
    fn stream_states_name_what_is_in_the_way() {
        let state = |edit: fn(&mut Facts)| {
            let mut f = with_phone();
            edit(&mut f);
            let s = build(f).streams;
            (s.pc_audio.state, s.pc_audio.level, s.mic.state, s.mic.reason)
        };
        use {MicState as M, PcAudioState as P};
        assert_eq!(state(|f| f.settings.service_enabled = false), (P::Off, 0.0, M::Off, None));
        assert_eq!(state(|f| f.status.phone_extra.as_mut().unwrap().muted = true).0, P::Off);
        assert_eq!(state(|f| f.devices.default_render_id = None).0, P::Blocked);
        assert_eq!(state(|f| f.status.pc_audio.active = false).0, P::Idle);
        assert_eq!(state(|f| f.status.phone.as_mut().unwrap().mic = false).2, M::Off);
        assert_eq!(state(|f| f.status.mic.active = false).2, M::Waiting);
        let blocked = state(|f| f.status.phone.as_mut().unwrap().mic_ready = false);
        assert_eq!((blocked.2, blocked.3), (M::Blocked, Some(MicReason::PhoneApp)));
        assert_eq!(state(|f| f.devices.cable_capture_id = None).3, Some(MicReason::NoCable));
    }
}
