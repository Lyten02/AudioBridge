//! Resolves one UI request on the phone. Pure: commands for a PC and `wake` come back as [`Native`] for the engine,
//! those that need Android as [`Action`] for Kotlin, which then shows the UI `reply` or `failed`.

use audiobridge_core::session::PcRequest;
use audiobridge_ui_contract::{
    parse_request, Command, Device, Event, Fault, Headset, Kind, Request, Setting, SetupStep, State, SELF_TARGET,
};
use serde::Serialize;

/// Carried out by `UiBridge.kt`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum Action {
    Service { on: bool },
    Mic { on: bool },
    Volume { percent: u8 },
    /// The full set.
    MutedPcs { ids: Vec<String> },
    Headset { headset: Headset },
    Unpair { id: String },
    Setup { step: SetupStep },
    Scan,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Native {
    Pc { peer_id: String, req: PcRequest },
    Wake,
}

/// `NativeBridge.uiCommand` result.
#[derive(Debug, Serialize)]
pub struct Answer {
    /// For the UI: final without an action, otherwise once the action succeeded.
    pub reply: Event,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<Action>,
    /// For the UI if the action failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<Event>,
}

impl Answer {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

enum Step {
    Kotlin(Action),
    Native(Native),
}

pub fn resolve(json: &str, state: &State) -> (Answer, Option<Native>) {
    let done = |re, result| Answer { reply: Event::reply(re, result), action: None, failed: None };
    let Request { id, command } = match parse_request(json) {
        Ok(request) => request,
        Err((re, fault)) => return (done(re, Err(fault)), None),
    };
    match step(command, state) {
        Ok(Step::Native(native)) => (done(id, Ok(())), Some(native)),
        Ok(Step::Kotlin(action)) => {
            let failed = Event::reply(id.clone(), Err(Fault::failed("Android refused it")));
            (Answer { reply: Event::reply(id, Ok(())), action: Some(action), failed: Some(failed) }, None)
        }
        Err(fault) => (done(id, Err(fault)), None),
    }
}

fn step(command: Command, state: &State) -> Result<Step, Fault> {
    Ok(match command {
        Command::Set { target, key, value } => {
            let device = find(state, &target)?;
            let setting = device.setting(&key, &value)?;
            match (device.kind, setting.pc_request()) {
                (Kind::Pc, Some(req)) => Step::Native(Native::Pc { peer_id: device.id.clone(), req }),
                _ => Step::Kotlin(own_setting(setting, state)?),
            }
        }
        Command::Media { target, action } => {
            let device = find(state, &target)?;
            if device.kind != Kind::Pc {
                return Err(Fault::unsupported("the phone has no media session"));
            }
            if device.caps.is_empty() {
                return Err(Fault::offline("the device is not connected"));
            }
            Step::Native(Native::Pc { peer_id: device.id.clone(), req: PcRequest::Media(action.into()) })
        }
        Command::Service { on } => Step::Kotlin(Action::Service { on }),
        Command::Unpair { target } => Step::Kotlin(Action::Unpair { id: paired(state, &target)? }),
        Command::Wake if !state.service => return Err(Fault::failed("the service is off")),
        Command::Wake => Step::Native(Native::Wake),
        Command::Setup { step } => Step::Kotlin(Action::Setup { step }),
        Command::Scan => Step::Kotlin(Action::Scan),
        Command::Pairing | Command::Quit | Command::Unknown => {
            return Err(Fault::unsupported("not a command of a phone"));
        }
    })
}

fn own_setting(setting: Setting, state: &State) -> Result<Action, Fault> {
    Ok(match setting {
        Setting::Mic(on) => Action::Mic { on },
        Setting::Volume(percent) => Action::Volume { percent },
        Setting::MutedPcs(ids) => {
            Action::MutedPcs { ids: ids.iter().map(|id| paired(state, id)).collect::<Result<_, _>>()? }
        }
        Setting::Headset(headset) => {
            if let Some(target) = &headset.target {
                paired(state, target)?;
            }
            Action::Headset { headset }
        }
        other => return Err(Fault::unsupported(format!("{} is not a setting of the phone itself", other.key()))),
    })
}

fn paired(state: &State, id: &str) -> Result<String, Fault> {
    let found = state.peers.iter().find(|p| p.id == id);
    found.map(|p| p.id.clone()).ok_or_else(|| Fault::invalid("unknown PC"))
}

fn find<'a>(state: &'a State, target: &str) -> Result<&'a Device, Fault> {
    if target == SELF_TARGET || (!target.is_empty() && target == state.this.id) {
        return Ok(&state.this);
    }
    state.peers.iter().find(|p| p.id == target).ok_or_else(|| Fault::invalid("unknown device"))
}

#[cfg(test)]
mod tests {
    use audiobridge_core::session::MediaCommand;
    use serde_json::{json, Value};

    use super::*;
    use crate::ui_state::tests::{sample, LAPTOP, PC};

    fn run(state: &State, request: Value) -> (Value, Option<Native>) {
        let (answer, native) = resolve(&request.to_string(), state);
        (serde_json::from_str(&answer.to_json()).unwrap(), native)
    }

    #[test]
    fn requests_for_a_pc_are_sent_by_the_engine() {
        let state = sample("state-phone-two-pcs.json");
        let set = |target: &str, key: &str, value: Value| {
            run(&state, json!({"id": "1", "cmd": "set", "target": target, "key": key, "value": value}))
        };
        let (answer, native) = set(PC, "phoneOnly", json!(true));
        assert_eq!(answer, json!({"reply": {"type": "ok", "re": "1"}}));
        assert_eq!(native, Some(Native::Pc { peer_id: PC.into(), req: PcRequest::PhoneOnly(true) }));
        // the laptop runs protocol 3
        let (answer, native) = set(LAPTOP, "phoneOnly", json!(true));
        assert_eq!((&answer["reply"]["code"], native), (&json!("unsupported"), None));
        let (_, native) = run(&state, json!({"id": "2", "cmd": "media", "target": PC, "action": "next"}));
        assert_eq!(native, Some(Native::Pc { peer_id: PC.into(), req: PcRequest::Media(MediaCommand::Next) }));
    }

    #[test]
    fn the_phones_own_settings_go_to_kotlin() {
        let state = sample("state-phone-two-pcs.json");
        let set = |key: &str, value: Value| {
            run(&state, json!({"id": "1", "cmd": "set", "target": "self", "key": key, "value": value})).0
        };
        assert_eq!(
            set("volume", json!(25)),
            json!({
                "reply": {"type": "ok", "re": "1"},
                "action": {"do": "volume", "percent": 25},
                "failed": {"type": "error", "re": "1", "code": "failed", "message": "Android refused it"}
            })
        );
        assert_eq!(set("mutedPcs", json!([PC]))["action"], json!({"do": "mutedPcs", "ids": [PC]}));
        assert_eq!(set("mutedPcs", json!(["x"]))["reply"]["code"], "invalid");
        let headset = json!({"enabled": true, "single": false, "double": "next", "triple": "none", "target": PC});
        assert_eq!(set("headset", headset.clone())["action"], json!({"do": "headset", "headset": headset}));
        assert_eq!(set("muted", json!(true))["reply"]["code"], "unsupported");
    }

    #[test]
    fn commands_without_a_connection() {
        let state = sample("state-phone-setup.json");
        let code = |request: Value| run(&state, request).0["reply"]["code"].clone();
        assert_eq!(code(json!({"id": "", "cmd": "set", "target": PC, "key": "volume", "value": 1})), "offline");
        assert_eq!(code(json!({"id": "", "cmd": "media", "target": PC, "action": "play"})), "offline");
        assert_eq!(code(json!({"id": "", "cmd": "wake"})), "failed");
        assert_eq!(code(json!({"id": "", "cmd": "pairing"})), "unsupported");
        let action = |request: Value| run(&state, request).0["action"].clone();
        assert_eq!(action(json!({"id": "", "cmd": "unpair", "target": PC})), json!({"do": "unpair", "id": PC}));
        assert_eq!(action(json!({"id": "", "cmd": "setup", "step": "battery"})), json!({"do": "setup", "step": "battery"}));
        assert_eq!(action(json!({"id": "", "cmd": "scan"})), json!({"do": "scan"}));
    }
}
