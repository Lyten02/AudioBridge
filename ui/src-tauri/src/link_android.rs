use tauri::{ipc::Channel, Builder, Wry};

use crate::{LaunchOptions, LinkEvent};

#[derive(Default)]
pub struct Link;

impl Link {
    pub fn open(&self, _events: Channel<LinkEvent>) -> Result<(), String> {
        Err("not implemented".into())
    }

    pub fn send(&self, _json: String) -> Result<(), String> {
        Err("not implemented".into())
    }
}

pub fn configure(builder: Builder<Wry>) -> Builder<Wry> {
    builder.manage(LaunchOptions::default()).manage(Link)
}
