//! The samples in docs/ui-contract are what every UI is written against: the types must read them and write
//! exactly the same JSON back.

use std::path::PathBuf;

use audiobridge_ui_contract::*;
use serde_json::Value;

fn sample(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/ui-contract").join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Numbers compare as f64 so that `0` and `0.0` are the same JSON number.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => (a.as_f64().unwrap() - b.as_f64().unwrap()).abs() < 1e-6,
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b)),
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| same(v, w)))
        }
        _ => a == b,
    }
}

fn assert_round_trip(json: &Value) -> Event {
    let event: Event = serde_json::from_value(json.clone()).unwrap_or_else(|e| panic!("{e}: {json}"));
    let written: Value = serde_json::from_str(&event.to_json()).unwrap();
    assert!(same(json, &written), "sample {json}\nwritten {written}");
    event
}

#[test]
fn state_samples_round_trip() {
    for name in [
        "state-pc-no-phone.json",
        "state-pc-phone.json",
        "state-phone-two-pcs.json",
        "state-phone-no-pc.json",
        "state-phone-setup.json",
    ] {
        let event = assert_round_trip(&serde_json::from_str(&sample(name)).unwrap());
        let Event::State(state) = event else { panic!("{name} is not a state") };
        assert!(state.this.link.is_none(), "{name}");
        assert!(state.peers.iter().all(|p| p.link.is_some() && p.kind != state.this.kind), "{name}");
        // A device can only offer settings it has.
        for device in std::iter::once(&state.this).chain(&state.peers) {
            for key in &device.caps {
                let bad = Setting::parse(device.kind, key, &Value::Null).unwrap_err();
                assert_eq!(bad.code, ErrorCode::Invalid, "{name}: unknown cap {key}");
            }
        }
    }
}

#[test]
fn event_samples_round_trip() {
    let events: Vec<Value> = serde_json::from_str(&sample("events.json")).unwrap();
    assert!(!events.is_empty());
    events.iter().for_each(|e| {
        assert_round_trip(e);
    });
}

#[test]
fn command_samples_parse() {
    let commands: Vec<Value> = serde_json::from_str(&sample("commands.json")).unwrap();
    assert!(!commands.is_empty());
    for json in commands {
        let request = parse_request(&json.to_string()).unwrap_or_else(|(_, f)| panic!("{f:?}: {json}"));
        assert_eq!(serde_json::to_value(&request).unwrap(), json);
        if let Command::Set { key, value, .. } = &request.command {
            let ok = [Kind::Pc, Kind::Phone].iter().any(|k| Setting::parse(*k, key, value).is_ok());
            assert!(ok, "{json}");
        }
    }
}

#[test]
fn bad_requests_are_answered_with_their_id() {
    let fault = |line: &str| parse_request(line).unwrap_err();
    let (re, f) = fault(r#"{"id":"7","cmd":"fly"}"#);
    assert_eq!((re.as_str(), f.code), ("7", ErrorCode::Unsupported));
    let (re, f) = fault(r#"{"id":"8","cmd":"service"}"#);
    assert_eq!((re.as_str(), f.code), ("8", ErrorCode::Invalid));
    assert_eq!(fault("{").1.code, ErrorCode::Invalid);
    assert_eq!(fault(&" ".repeat(MAX_LINE + 1)).1.code, ErrorCode::Invalid);
}

#[test]
fn set_values_are_validated_by_device_kind() {
    let code = |k, key, v: Value| Setting::parse(k, key, &v).unwrap_err().code;
    assert_eq!(code(Kind::Pc, "volume", 101.into()), ErrorCode::Invalid);
    assert_eq!(code(Kind::Pc, "volume", (-1).into()), ErrorCode::Invalid);
    assert_eq!(code(Kind::Pc, "mic", 1.into()), ErrorCode::Invalid);
    assert_eq!(code(Kind::Pc, "headset", true.into()), ErrorCode::Unsupported);
    assert_eq!(code(Kind::Phone, "phoneOnly", true.into()), ErrorCode::Unsupported);
    assert_eq!(code(Kind::Phone, "micReady", true.into()), ErrorCode::Unsupported);
}

#[test]
fn the_pairing_uri_never_reaches_debug_output() {
    let event = Event::Pairing { re: "1".into(), uri: "audiobridge://secret".into() };
    assert!(!format!("{event:?}").contains("audiobridge://"));
}
