//! The “Phone only” row of the window (Linux local mute): a switch under “PC audio” and a
//! subtitle that says what the engine is doing right now. Part of `ui` (uses its widgets); the
//! mode itself lives in `linux/audio/local_policy.rs`.

use audiobridge_core::session::{ConnState, Status};
use eframe::egui::Ui;

use super::{card, switch_row, CARD, CARD_STROKE};
use crate::audio::LocalMuteState;
use crate::settings::Settings;
use crate::shared::shared;

pub(super) fn row(ui: &mut Ui, settings: &Settings, status: &Status) {
    let sh = shared();
    let subtitle = subtitle(settings, status, sh.local_mute_state());
    card(ui, CARD, CARD_STROKE, |ui| {
        if switch_row(ui, "Phone only", Some(subtitle), settings.local_mute) {
            sh.set_local_mute(!settings.local_mute);
        }
    });
}

/// Only a confirmed takeover claims the switch (of the default output, not of apps that pin their
/// own target); every other state says what is happening instead.
fn subtitle(settings: &Settings, status: &Status, state: LocalMuteState) -> &'static str {
    if !settings.local_mute {
        return "When on, the default system output switches to the phone";
    }
    match state {
        LocalMuteState::Active => "Default output switched to the phone (apps not pinned to a device play only there)",
        LocalMuteState::Engaging => "Switching output to the phone…",
        LocalMuteState::Grace => "Phone disconnected — restoring sound to this device soon…",
        LocalMuteState::Manual => "Output chosen manually — sound plays on this device. Toggle to switch back",
        LocalMuteState::Unavailable => "Can't mute the computer: audio system unavailable, retrying",
        LocalMuteState::Off | LocalMuteState::Waiting if !settings.pc_audio_enabled => "Waiting for “PC audio” to be on",
        LocalMuteState::Off | LocalMuteState::Waiting if status.state != ConnState::Connected => {
            "Waiting for a phone"
        }
        LocalMuteState::Off | LocalMuteState::Waiting => "Switching output to the phone…",
    }
}
