//! Command line of `audiobridge-ui`.

use std::ffi::OsString;

use crate::LaunchOptions;

pub const USAGE: &str = "usage: audiobridge-ui [--pair | --fake <sample|file.json>]";

macro_rules! samples {
    ($($name:literal),+) => { &[$(($name, include_str!(concat!("../../../docs/ui-contract/", $name, ".json")))),+] };
}

/// States for `--fake` by name.
const SAMPLES: &[(&str, &str)] = samples!(
    "state-pc-phone",
    "state-pc-no-phone",
    "state-phone-two-pcs",
    "state-phone-no-pc",
    "state-phone-setup"
);

pub fn parse(args: impl Iterator<Item = OsString>) -> Result<LaunchOptions, String> {
    let args: Vec<OsString> = args.collect();
    let words: Vec<_> = args.iter().map(|arg| arg.to_string_lossy()).collect();
    match words.iter().map(|word| &**word).collect::<Vec<_>>()[..] {
        [] => Ok(LaunchOptions::default()),
        ["--pair"] => Ok(LaunchOptions { pair: true, fake: None }),
        ["--fake", sample] => {
            let state = match SAMPLES.iter().find(|(name, _)| *name == sample) {
                Some((_, state)) => (*state).to_owned(),
                None => std::fs::read_to_string(&args[1]).map_err(|e| format!("cannot read {sample}: {e}"))?,
            };
            Ok(LaunchOptions { pair: false, fake: Some(state) })
        }
        _ => Err(format!("unexpected arguments: {}", words.join(" "))),
    }
}
