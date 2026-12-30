//! The contract `State` of the phone (docs/UI-CONTRACT.md) from what Kotlin knows ([`UiFacts`]) and the hub status.
//! Pure. Kotlin's facts carry the settings, so the state is complete also while the service is off.

use audiobridge_core::session::{ConnState, HubStatus, PeerStatus};
use audiobridge_ui_contract::{
    os, Device, Headset, Kind, Link, LinkState, Media, MicReason, MicState, MicStream, Os, PcAudioState, PcAudioStream,
    Settings, SetupStep, State, Streams, TapAction,
};
use serde::Deserialize;

/// `NativeBridge.setUiFacts`: everything only the Android side knows, always sent whole.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UiFacts {
    pub service: bool,
    pub battery_paused: bool,
    pub pcs: Vec<PcFact>,
    pub mic: bool,
    /// The service may record right now.
    pub mic_ready: bool,
    pub mic_permission: bool,
    pub volume: Option<u8>,
    pub headset: Headset,
    pub setup: Vec<SetupStep>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct PcFact {
    pub id: String,
    pub name: String,
    pub muted: bool,
}

impl Default for UiFacts {
    fn default() -> Self {
        UiFacts {
            service: false,
            battery_paused: false,
            pcs: Vec::new(),
            mic: false,
            mic_ready: false,
            mic_permission: false,
            volume: None,
            headset: Headset {
                enabled: false,
                single: false,
                double: TapAction::PlayPause,
                triple: TapAction::Next,
                target: None,
            },
            setup: Vec::new(),
        }
    }
}

/// The phone itself; `id` is empty until its first connection.
#[derive(Clone, Debug, Default)]
pub struct Identity {
    pub id: String,
    pub name: String,
    pub app: String,
}

pub enum Net<'a> {
    /// The service does not run.
    Off,
    /// The hub is starting (or retrying to).
    Starting,
    Dormant,
    Up(&'a HubStatus),
}

pub fn build(me: &Identity, facts: &UiFacts, net: Net, capturing: bool, level: f32) -> State {
    let settings = Settings {
        mic: Some(facts.mic),
        volume: facts.volume,
        muted_pcs: Some(facts.pcs.iter().filter(|p| p.muted).map(|p| p.id.clone()).collect()),
        headset: Some(facts.headset.clone()),
        mic_ready: Some(facts.mic_ready),
        battery_paused: facts.battery_paused.then_some(true),
        ..Settings::default()
    };
    let hub = match &net {
        Net::Up(hub) if facts.service => Some(*hub),
        _ => None,
    };
    let known = |id: &str| hub.and_then(|h| h.peers.iter().find(|p| p.id == id));
    // Only paired PCs: the hub may still report one that was just removed.
    let connected: Vec<(&PcFact, &PeerStatus)> = facts
        .pcs
        .iter()
        .filter_map(|pc| known(&pc.id).filter(|p| p.status.state == ConnState::Connected).map(|p| (pc, p)))
        .collect();
    let peers = facts
        .pcs
        .iter()
        .map(|pc| match (&net, known(&pc.id)) {
            _ if !facts.service => away(pc, LinkState::Offline),
            (Net::Off, _) => away(pc, LinkState::Offline),
            (Net::Dormant, _) => away(pc, LinkState::Dormant),
            (_, Some(p)) if p.status.state == ConnState::Connected => online(pc, p),
            (_, Some(p)) if p.resting => away(pc, LinkState::Dormant),
            _ => away(pc, LinkState::Connecting),
        })
        .collect();
    State {
        service: facts.service,
        this: Device {
            id: me.id.clone(),
            name: me.name.clone(),
            kind: Kind::Phone,
            os: Some(Os::Android),
            app: Some(me.app.clone()),
            link: None,
            caps: settings.settable(),
            settings,
        },
        peers,
        streams: Streams {
            pc_audio: PcAudioStream::new(pc_audio(facts, &connected), level),
            mic: mic(facts, &connected, capturing),
        },
        media: media(&connected),
        setup: facts.setup.clone(),
    }
}

fn online(pc: &PcFact, p: &PeerStatus) -> Device {
    let s = &p.status;
    let settings = Settings::of_pc(&s.pc, &s.pc_extra);
    Device {
        id: pc.id.clone(),
        name: s.peer_name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| pc.name.clone()),
        kind: Kind::Pc,
        os: s.peer_info.as_ref().and_then(|i| i.os).map(os),
        app: s.peer_info.as_ref().map(|i| i.app_version.clone()),
        link: Some(Link::connected(s, &s.pc_audio)),
        caps: settings.settable(),
        settings,
    }
}

fn away(pc: &PcFact, link: LinkState) -> Device {
    Device {
        id: pc.id.clone(),
        name: pc.name.clone(),
        kind: Kind::Pc,
        os: None,
        app: None,
        link: Some(Link::without_stats(link)),
        caps: Vec::new(),
        settings: Settings::default(),
    }
}

fn pc_audio(facts: &UiFacts, connected: &[(&PcFact, &PeerStatus)]) -> PcAudioState {
    let mut heard = connected.iter().filter(|(pc, p)| !pc.muted && p.status.pc.audio).peekable();
    if !facts.service || (!connected.is_empty() && heard.peek().is_none()) {
        PcAudioState::Off
    } else if heard.any(|(_, p)| p.status.pc_audio.active) {
        PcAudioState::Playing
    } else {
        PcAudioState::Idle
    }
}

fn mic(facts: &UiFacts, connected: &[(&PcFact, &PeerStatus)], capturing: bool) -> MicStream {
    let blocked = |reason| (MicState::Blocked, Some(reason));
    let (state, reason) = if !facts.service || !facts.mic {
        (MicState::Off, None)
    } else if !facts.mic_permission {
        blocked(MicReason::Permission)
    } else if connected.is_empty() {
        blocked(MicReason::Offline)
    } else if !connected.iter().any(|(_, p)| p.status.pc.mic) {
        (MicState::Off, None)
    } else if !facts.mic_ready {
        blocked(MicReason::PhoneApp)
    } else if capturing {
        (MicState::Live, None)
    } else {
        (MicState::Waiting, None)
    };
    // The PCs do not tell which app records.
    MicStream { state, reason, used_by: Vec::new() }
}

/// The PC that plays, else the first one with a media session.
fn media(connected: &[(&PcFact, &PeerStatus)]) -> Option<Media> {
    let mut sessions: Vec<Media> =
        connected.iter().filter_map(|(pc, p)| Media::of(&p.status.media, &pc.id)).collect();
    let index = sessions.iter().position(|m| m.playing).unwrap_or(0);
    (!sessions.is_empty()).then(|| sessions.swap_remove(index))
}

#[cfg(test)]
pub(crate) mod tests {
    use audiobridge_core::session::{
        PathKind, PcControls, PcExtra, PcMedia, PeerInfo, Playback, Status, StreamStats, Volume,
    };
    use audiobridge_ui_contract::Event;

    use super::*;
    use crate::status::tests::connected as status;

    pub const PC: &str = "7c1f0e6ad2b94c3f8e5a61d0b7f2934c5e8d1a06f3b2c7d9e4f50a1b6c8d2e3f";
    pub const LAPTOP: &str = "a94b3d5e1f6072c8b9d0e1f2a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4c5d6";

    pub fn sample(name: &str) -> State {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ui-contract/").to_owned() + name;
        match serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap() {
            Event::State(state) => *state,
            other => panic!("{other:?}"),
        }
    }

    fn me(id: &str) -> Identity {
        Identity { id: id.into(), name: "POCO F5".into(), app: "0.5.0".into() }
    }

    /// As Kotlin sends them (`UiFactsTest.kt` checks the other side).
    fn facts(json: &str) -> UiFacts {
        serde_json::from_str(json).unwrap()
    }

    fn two_pcs() -> (UiFacts, HubStatus) {
        let facts = facts(&format!(
            r#"{{"service":true,"mic":true,"micReady":true,"micPermission":true,"volume":60,"setup":[],
            "pcs":[{{"id":"{PC}","name":"old name","muted":false}},{{"id":"{LAPTOP}","name":"LAPTOP","muted":true}}],
            "headset":{{"enabled":true,"single":true,"double":"play_pause","triple":"volume_up","target":"{PC}"}}}}"#
        ));
        let pc = Status {
            path: Some(PathKind::Tailscale),
            rtt_ms: Some(12.3),
            pc_audio: StreamStats { active: true, buffer_ms: 55.2, kbps: 191.6, ..Default::default() },
            mic: StreamStats::default(),
            pc: PcControls {
                audio: true,
                mic: true,
                mic_default: true,
                volume: Some(Volume { level: 45, muted: false }),
            },
            peer_info: Some(PeerInfo {
                os: Some(audiobridge_core::session::Os::Linux),
                app_version: "0.5.0".into(),
            }),
            pc_extra: PcExtra { phone_only: Some(false), autostart: Some(true) },
            media: PcMedia {
                playback: Playback::Paused,
                app: "Firefox".into(),
                title: "Лекция 4".into(),
                artist: String::new(),
            },
            ..status(Some("lyten-pc"))
        };
        let laptop = Status {
            path: Some(PathKind::Lan),
            rtt_ms: Some(4.0),
            pc_audio: StreamStats::default(),
            mic: StreamStats::default(),
            pc: PcControls {
                audio: true,
                mic: false,
                mic_default: false,
                volume: Some(Volume { level: 30, muted: true }),
            },
            media: PcMedia::default(),
            ..status(None)
        };
        let peer = |id: &str, status, muted| PeerStatus { id: id.into(), status, muted, resting: false };
        let hub = HubStatus {
            peers: vec![peer(PC, pc, false), peer(LAPTOP, laptop, true)],
            mic_enabled: true,
            mic_wanted: false,
            pc_audio_active: true,
        };
        (facts, hub)
    }

    #[test]
    fn reproduces_the_published_samples() {
        let (two, hub) = two_pcs();
        let phone = "3e5d7c9b1a2f4e6d8c0b9a7f5e3d1c2b4a6f8e0d9c7b5a3f1e2d4c6b8a0f9e7d";
        assert_eq!(build(&me(phone), &two, Net::Up(&hub), false, 0.3141), sample("state-phone-two-pcs.json"));

        let headset = r#"{"enabled":true,"single":false,"double":"play_pause","triple":"next","target":null}"#;
        let no_pc = facts(&format!(
            r#"{{"service":true,"mic":true,"micReady":true,"micPermission":true,"volume":60,"headset":{headset}}}"#
        ));
        assert_eq!(build(&me(""), &no_pc, Net::Off, false, 0.0), sample("state-phone-no-pc.json"));

        let setup = facts(&format!(
            r#"{{"service":false,"batteryPaused":true,"mic":true,"volume":60,"headset":{headset},"pcs":[{{"id":"{PC}","name":"lyten-pc"}}],
            "setup":["notifications","microphone","battery","autostart"]}}"#
        ));
        assert_eq!(build(&me(""), &setup, Net::Off, false, 0.0), sample("state-phone-setup.json"));
    }

    #[test]
    fn links_follow_the_search() {
        let (facts, mut hub) = two_pcs();
        hub.peers[0].status.state = ConnState::Reconnecting;
        hub.peers[1].status.state = ConnState::Reconnecting;
        hub.peers[1].resting = true;
        let links = |net| -> Vec<LinkState> {
            build(&me(""), &facts, net, false, 0.0).peers.iter().map(|p| p.link.as_ref().unwrap().state).collect()
        };
        assert_eq!(links(Net::Up(&hub)), [LinkState::Connecting, LinkState::Dormant]);
        assert_eq!(links(Net::Dormant), [LinkState::Dormant; 2]);
        assert_eq!(links(Net::Starting), [LinkState::Connecting; 2]);
        assert_eq!(links(Net::Off), [LinkState::Offline; 2]);
    }

    #[test]
    fn stream_states_name_what_is_in_the_way() {
        let state = |edit: fn(&mut UiFacts), capturing| {
            let (mut facts, hub) = two_pcs();
            edit(&mut facts);
            let s = build(&me(""), &facts, Net::Up(&hub), capturing, 0.5).streams;
            (s.pc_audio.state, s.mic.state, s.mic.reason)
        };
        use {MicState as M, PcAudioState as P};
        assert_eq!(state(|_| (), true), (P::Playing, M::Live, None));
        assert_eq!(state(|f| f.pcs[0].muted = true, false).0, P::Off);
        assert_eq!(state(|f| f.mic_permission = false, false).2, Some(MicReason::Permission));
        assert_eq!(state(|f| f.mic_ready = false, false).2, Some(MicReason::PhoneApp));
        assert_eq!(state(|f| f.mic = false, false).1, M::Off);
        assert_eq!(state(|f| f.service = false, false), (P::Off, M::Off, None));
    }
}
