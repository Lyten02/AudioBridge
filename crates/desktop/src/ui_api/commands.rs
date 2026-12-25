//! Carries out UI requests. A setting of this PC becomes the same `PcRequest` a phone would send, so both take
//! one path (`Shared::apply_request`); a setting of the phone is forwarded to it.

use audiobridge_ui_contract::{Command, Device, Event, Fault, Kind, Request, State, SELF_TARGET};

use super::snapshot;
use crate::shared::shared;

pub struct Done {
    pub event: Event,
    /// Exit once the reply is written.
    pub quit: bool,
}

pub fn execute(client: u64, request: Request) -> Done {
    let Request { id, command } = request;
    let what = describe(&command);
    let quit = command == Command::Quit;
    if command == Command::Pairing {
        let event = match shared().pairing_uri() {
            Some(uri) => Event::Pairing { re: id, uri },
            None => Event::reply(id, Err(Fault::failed("no pairing code yet: switch the service on once"))),
        };
        return Done { event, quit };
    }
    let result = run(command);
    match &result {
        Ok(()) => tracing::debug!(component = "ui-api", phase = "applied", client, request = %what),
        Err(f) => {
            tracing::info!(component = "ui-api", phase = "refused", client, request = %what, code = ?f.code, reason = %f.message)
        }
    }
    Done { event: Event::reply(id, result), quit }
}

fn describe(command: &Command) -> String {
    match command {
        Command::Set { key, value, .. } => format!("set {key}={value}"),
        other => format!("{other:?}"),
    }
}

fn run(command: Command) -> Result<(), Fault> {
    let sh = shared();
    match command {
        Command::Set { target, key, value } => {
            let state = snapshot::current(0.0);
            let device = find(&state, &target)?;
            let setting = device.setting(&key, &value)?;
            match (device.kind, setting.pc_request()) {
                (Kind::Pc, Some(request)) => {
                    sh.apply_request(request).map_err(|e| Fault::failed(format!("{e:#}")))
                }
                _ => sent(sh.request_phone(setting.phone_request()?)),
            }
        }
        Command::Service { on } => {
            sh.set_enabled(on);
            Ok(())
        }
        Command::Media { target, action } => {
            let state = snapshot::current(0.0);
            if find(&state, &target)?.kind != Kind::Pc {
                return Err(Fault::unsupported("the phone has no media session"));
            }
            if sh.send_media(action.into()) { Ok(()) } else { Err(Fault::failed("the service is off")) }
        }
        // Answered by `execute`.
        Command::Pairing | Command::Quit => Ok(()),
        Command::Unpair { .. } | Command::Wake | Command::Setup { .. } | Command::Scan | Command::Unknown => {
            Err(Fault::unsupported("not a command of a PC"))
        }
    }
}

fn sent(sent: bool) -> Result<(), Fault> {
    if sent { Ok(()) } else { Err(Fault::offline("the phone is not connected")) }
}

fn find<'a>(state: &'a State, target: &str) -> Result<&'a Device, Fault> {
    if target == SELF_TARGET || (!target.is_empty() && target == state.this.id) {
        return Ok(&state.this);
    }
    state.peers.iter().find(|p| p.id == target).ok_or_else(|| Fault::invalid("unknown device"))
}
