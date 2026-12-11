//! The «Только на телефоне» row of the window (Linux local mute): a switch under «Звук ПК» and a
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
        if switch_row(ui, "Только на телефоне", Some(subtitle), settings.local_mute) {
            sh.set_local_mute(!settings.local_mute);
        }
    });
}

/// Only a confirmed takeover claims the switch (of the default output, not of apps that pin their
/// own target); every other state says what is happening instead.
fn subtitle(settings: &Settings, status: &Status, state: LocalMuteState) -> &'static str {
    if !settings.local_mute {
        return "При включении системный вывод переключится на телефон (колонки и наушники устройства замолчат)";
    }
    match state {
        LocalMuteState::Active => "Выход по умолчанию переключён на телефон (приложения без жёсткой привязки идут только туда)",
        LocalMuteState::Engaging => "Переключаю вывод на телефон…",
        LocalMuteState::Grace => "Телефон отключился — скоро верну звук на устройство…",
        LocalMuteState::Manual => "Выход выбран вручную — звук идёт на устройство. Переключите, чтобы вернуть",
        LocalMuteState::Unavailable => "Не получается заглушить компьютер: звуковая система недоступна, пробую снова",
        LocalMuteState::Off | LocalMuteState::Waiting if !settings.pc_audio_enabled => "Ждёт включения «Звук ПК»",
        LocalMuteState::Off | LocalMuteState::Waiting if status.state != ConnState::Connected => {
            "Ждёт подключения телефона"
        }
        LocalMuteState::Off | LocalMuteState::Waiting => "Переключаю вывод на телефон…",
    }
}
