//! `audiobridge ctl …`: a thin client of the UI socket for scripts and checks.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

use anyhow::{bail, Context, Result};
use audiobridge_ui_contract::{Command, Event, Kind, Request, State, SELF_TARGET};
use serde_json::Value;

use crate::paths;

const USAGE: &str = "\
Usage: audiobridge ctl <command>
  state                        print the current state (one JSON line)
  watch                        print every state until interrupted
  send '<json>'                send one request, print the answer
  set <pc|phone> <key> <value> change a setting; the value is JSON: 40, true, '{\"enabled\":true,…}'
Exit codes: 0 ok, 1 error, 3 the service is not running. Format: docs/UI-CONTRACT.md";

const NOT_RUNNING: u8 = 3;

pub fn run(args: &[String]) -> ExitCode {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let action = match args[..] {
        ["state"] => Action::State,
        ["watch"] => Action::Watch,
        ["send", json] => Action::Send(json),
        ["set", target @ ("pc" | "phone"), key, value] => Action::Set { target, key, value },
        ["--help" | "-h" | "help"] => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    let Ok(stream) = UnixStream::connect(paths::ui_socket()) else {
        eprintln!("error: the AudioBridge service is not running");
        return NOT_RUNNING.into();
    };
    match perform(stream, action) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

enum Action<'a> {
    State,
    Watch,
    Send(&'a str),
    Set { target: &'a str, key: &'a str, value: &'a str },
}

fn perform(stream: UnixStream, action: Action) -> Result<ExitCode> {
    let mut client = Client { read: BufReader::new(stream.try_clone()?), write: stream };
    let (line, state) = client.next_state()?;
    match action {
        Action::State => print!("{line}"),
        Action::Watch => {
            let mut out = std::io::stdout();
            let mut line = line;
            // A closed pipe (`ctl watch | head`) is a normal end.
            while out.write_all(line.as_bytes()).and_then(|()| out.flush()).is_ok() {
                line = client.next_state()?.0;
            }
        }
        Action::Send(json) => return client.request(json),
        Action::Set { target, key, value } => {
            let target = match target {
                "pc" => SELF_TARGET.to_owned(),
                _ => match state.peers.into_iter().find(|p| p.kind == Kind::Phone) {
                    Some(phone) => phone.id,
                    None => bail!("no phone has been connected yet"),
                },
            };
            let value: Value = serde_json::from_str(value).with_context(|| format!("{value:?} is not JSON"))?;
            let command = Command::Set { target, key: key.to_owned(), value };
            return client.request(&serde_json::to_string(&Request { id: "ctl".into(), command })?);
        }
    }
    Ok(ExitCode::SUCCESS)
}

struct Client {
    read: BufReader<UnixStream>,
    write: UnixStream,
}

impl Client {
    fn next(&mut self) -> Result<(String, Event)> {
        loop {
            let mut line = String::new();
            if self.read.read_line(&mut line).context("reading")? == 0 {
                bail!("the service closed the connection");
            }
            // An event of a newer service is not for us.
            if let Ok(event) = serde_json::from_str(&line) {
                return Ok((line, event));
            }
        }
    }

    fn next_state(&mut self) -> Result<(String, State)> {
        loop {
            if let (line, Event::State(state)) = self.next()? {
                return Ok((line, *state));
            }
        }
    }

    /// Sends one request and prints its answer.
    fn request(&mut self, json: &str) -> Result<ExitCode> {
        self.write.write_all(format!("{}\n", json.trim().replace('\n', " ")).as_bytes()).context("sending")?;
        loop {
            let (line, event) = self.next()?;
            match event {
                Event::Hello { .. } | Event::State(_) => {}
                Event::Error { .. } => {
                    print!("{line}");
                    return Ok(ExitCode::FAILURE);
                }
                Event::Ok { .. } | Event::Pairing { .. } => {
                    print!("{line}");
                    return Ok(ExitCode::SUCCESS);
                }
            }
        }
    }
}
