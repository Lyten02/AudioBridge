//! Service -> UI messages.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::state::{Kind, State};
use crate::API;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorCode {
    /// The owner of the setting is not connected.
    Offline,
    /// This device or the other side does not know the command or key.
    Unsupported,
    /// Malformed JSON, unknown target or a bad value.
    Invalid,
    /// Accepted but could not be carried out.
    Failed,
}

/// Why a command was refused; becomes [`Event::Error`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub code: ErrorCode,
    pub message: String,
}

impl Fault {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Fault { code, message: message.into() }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Invalid, message)
    }

    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Unsupported, message)
    }

    pub fn offline(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Offline, message)
    }

    pub fn failed(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Failed, message)
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Event {
    Hello {
        api: u32,
        app: String,
        #[serde(rename = "self")]
        this: Kind,
    },
    State(Box<State>),
    Ok {
        re: String,
    },
    Error {
        re: String,
        code: ErrorCode,
        message: String,
    },
    /// Answer to `pairing`. `uri` is a secret.
    Pairing {
        re: String,
        uri: String,
    },
}

impl Event {
    pub fn hello(app: &str, this: Kind) -> Self {
        Event::Hello { api: API, app: app.to_owned(), this }
    }

    /// The answer to request `re`.
    pub fn reply(re: String, result: Result<(), Fault>) -> Self {
        match result {
            Ok(()) => Event::Ok { re },
            Err(Fault { code, message }) => Event::Error { re, code, message },
        }
    }

    /// One JSON object without a trailing newline.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("contract types always serialize")
    }
}

/// Never prints the pairing URI.
impl fmt::Debug for Event {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Event::Pairing { re, .. } => write!(f, "Pairing {{ re: {re:?}, uri: <secret> }}"),
            Event::Hello { app, this, .. } => write!(f, "Hello {{ app: {app:?}, self: {this:?} }}"),
            Event::State(s) => s.fmt(f),
            Event::Ok { re } => write!(f, "Ok {{ re: {re:?} }}"),
            Event::Error { re, code, message } => write!(f, "Error {{ re: {re:?}, {code:?}: {message:?} }}"),
        }
    }
}
