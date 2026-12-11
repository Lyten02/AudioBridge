//! PipeWire shell of the «Только на телефоне» mode (local mute): owns the `audiobridge_out` null
//! sink, writes `default.configured.audio.sink`, unpins app streams and runs `local_policy` plans in
//! order. Phases (the `phase` log field): create → set-default → unpin → restore → destroy.
//! Decides nothing itself (`local_policy` does) and never touches hardware sinks' volume or mute.

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use pipewire as pw;
use pw::node::Node;
use pw::properties::properties;
use pw::proxy::{ProxyListener, ProxyT};

use super::graph::node_name_json;
use super::local_policy::{Action, Inputs, LocalMuteState, LocalPolicy, Observed};
use super::{AudioMsg, AudioSender, Ctx, Engine, Ev, Session};

/// `node.name` of the silent output that apps play to while the mode is active.
pub const LOCAL_SINK_NAME: &str = "audiobridge_out";
/// What mixers and the output menu show for it (same style as the virtual mic).
pub const LOCAL_SINK_DESC: &str = "AudioBridge: только телефон";
/// How long shutdown waits for restore → destroy before quitting anyway.
const STOP_WAIT: Duration = Duration::from_millis(1500);
const CONFIGURED_SINK: &str = "default.configured.audio.sink";
const TARGET_KEYS: [&str; 2] = ["target.object", "target.node"];

/// Engine-lifetime part of the mode: survives PipeWire reconnects.
pub(super) struct LocalCtl {
    policy: LocalPolicy,
    alarm: Alarm,
    reported: Option<LocalMuteState>,
    /// Shutdown requested: finish restore → destroy, but quit by this moment regardless.
    stop_by: Option<Instant>,
}

impl LocalCtl {
    pub fn new(wake: AudioSender) -> Self {
        Self { policy: LocalPolicy::default(), alarm: Alarm::spawn(wake), reported: None, stop_by: None }
    }

    /// The remembered user playback device (settings), a restore target after a crash.
    pub fn remember(&mut self, sink: Option<String>) {
        self.policy.remember(sink);
    }

    pub fn reconnected(&mut self) {
        self.policy.reconnected();
    }

    pub fn stop(&mut self) {
        self.stop_by.get_or_insert(Instant::now() + STOP_WAIT);
    }

    /// The alarm fired: a new deadline may be armed.
    pub fn woke(&mut self) {
        self.alarm.armed = None;
    }
}

/// Session-lifetime part: our node, and what unpinning app streams needs.
#[derive(Default)]
pub(super) struct LocalOut {
    sink: Option<LocalSink>,
    failed: bool,
    /// Playback streams of real apps: node id → `application.name`.
    app_streams: HashMap<u32, String>,
    /// Node ids with an explicit `target.*` in the `default` metadata ("-1" = follow the default).
    pinned: BTreeSet<u32>,
}

/// The null sink proxy; the listener drops before the proxy. No `object.linger`: the node dies
/// with the proxy and with our connection (crash, `kill -9`).
struct LocalSink {
    _listener: ProxyListener,
    _node: Node,
}

impl LocalOut {
    /// Records a node global if it is an app's playback stream. Skips streams without an
    /// `application.name`, EasyEffects and our own, and filter-chain/loopback halves (they carry a
    /// `node.link-group`): moving those would rewire the DSP itself.
    pub fn node_added<'p>(&mut self, id: u32, get: impl Fn(&str) -> Option<&'p str>) {
        if get("media.class") != Some("Stream/Output/Audio") || get("node.link-group").is_some() {
            return;
        }
        if let Some(app) = get("application.name").filter(|a| !matches!(*a, "EasyEffects" | "AudioBridge")) {
            self.app_streams.insert(id, app.to_owned());
        }
    }

    pub fn removed(&mut self, id: u32) {
        self.app_streams.remove(&id);
        self.pinned.remove(&id);
    }

    /// A `target.object`/`target.node` metadata change of stream `id`.
    pub fn target_changed(&mut self, id: u32, value: Option<&str>) {
        if value.is_some_and(|v| v != "-1") {
            self.pinned.insert(id);
        } else {
            self.pinned.remove(&id);
        }
    }

    pub fn failed(&mut self, reason: &str) {
        tracing::warn!(
            component = "local-out",
            phase = "create",
            sink = LOCAL_SINK_NAME,
            reason,
            "null sink failed; retrying on the next tick"
        );
        self.sink = None;
        self.failed = true;
    }

    /// Periodic retry after a failed creation.
    pub fn retry(&mut self) {
        self.failed = false;
    }
}

/// One policy step against the current graph. Returns true when nothing is left to undo during
/// shutdown (or its deadline passed), so the loop may quit.
pub(super) fn step(engine: &mut Engine, s: &mut Session, ctx: &Rc<Ctx>) -> bool {
    let now = Instant::now();
    if s.metadata.is_none() {
        // Defaults unknown (WirePlumber not there yet / gone): nothing can be restored.
        if engine.shutdown {
            s.local.sink = None;
        }
        return engine.shutdown;
    }
    let d = engine.desired;
    let inputs = Inputs {
        local_mute: d.local_mute,
        service_enabled: !engine.shutdown,
        pc_audio: d.pc_audio,
        connected: d.connected,
    };
    let plan = {
        let real: Vec<&str> = s.graph.real_sinks().collect();
        engine.local.policy.plan(inputs, &observe(s, &real), now)
    };
    for action in plan.actions {
        apply(action, s, ctx);
    }
    if engine.local.reported != Some(plan.state) {
        tracing::info!(component = "local-out", state = ?plan.state, "local mute state");
        (engine.hooks.on_local_mute)(plan.state);
        engine.local.reported = Some(plan.state);
    }
    if let Some(at) = plan.wake_at.into_iter().chain(engine.local.stop_by).min() {
        engine.local.alarm.at(at, now);
    }
    let settled = engine.local.policy.settled(&observe(s, &[]), now);
    engine.shutdown && (settled || engine.local.stop_by.is_some_and(|t| now >= t))
}

fn observe<'a>(s: &'a Session, real: &'a [&'a str]) -> Observed<'a> {
    Observed {
        configured: s.graph.defaults.configured_sink.as_deref(),
        effective: s.graph.defaults.sink.as_deref(),
        sink_held: s.local.sink.is_some(),
        sink_present: s.graph.find(LOCAL_SINK_NAME).is_some(),
        real_sinks: real,
    }
}

fn apply(action: Action, s: &mut Session, ctx: &Rc<Ctx>) {
    match action {
        Action::CreateSink => create(s, ctx),
        Action::SetDefaultOurs => set_configured(s, "set-default", Some(LOCAL_SINK_NAME)),
        Action::UnpinAppStreams => unpin(s),
        Action::RestoreDefault(target) => set_configured(s, "restore", target.as_deref()),
        Action::DestroySink => {
            if s.local.sink.take().is_some() {
                tracing::info!(
                    component = "local-out",
                    phase = "destroy",
                    sink = LOCAL_SINK_NAME,
                    "null sink destroyed"
                );
            }
        }
    }
}

fn create(s: &mut Session, ctx: &Rc<Ctx>) {
    if s.local.failed {
        return;
    }
    let props = properties! {
        "factory.name" => "support.null-audio-sink",
        *pw::keys::NODE_NAME => LOCAL_SINK_NAME,
        *pw::keys::NODE_DESCRIPTION => LOCAL_SINK_DESC,
        *pw::keys::MEDIA_CLASS => "Audio/Sink",
        "audio.position" => "FL,FR",
        "audio.rate" => "48000",
        // The sink's volume/mute (phone slider, volume keys, the panel) also scale its monitor,
        // which is what the loopback sends to the phone (measured on PipeWire 1.6.12).
        "monitor.channel-volumes" => "true",
        // Only our explicit choice makes it the default, never WirePlumber's own fallback.
        "priority.session" => "0",
        "device.icon-name" => "phone",
    };
    match s.core.create_object::<Node>("adapter", &props) {
        Ok(node) => {
            let post = ctx.poster();
            let listener = node
                .upcast_ref()
                .add_listener_local()
                .error(move |_seq, res, message| post(Ev::LocalSinkFailed(format!("{message} ({res})"))))
                .register();
            tracing::info!(component = "local-out", phase = "create", sink = LOCAL_SINK_NAME, "null sink requested");
            s.local.sink = Some(LocalSink { _listener: listener, _node: node });
        }
        Err(e) => s.local.failed(&e.to_string()),
    }
}

fn set_configured(s: &Session, phase: &'static str, sink: Option<&str>) {
    let Some((_, metadata, _)) = &s.metadata else {
        tracing::warn!(component = "local-out", phase, reason = "no default metadata", "default sink unchanged");
        return;
    };
    match sink {
        Some(name) => metadata.set_property(0, CONFIGURED_SINK, Some("Spa:String:JSON"), Some(&node_name_json(name))),
        None => metadata.set_property(0, CONFIGURED_SINK, None, None),
    }
    tracing::info!(component = "local-out", phase, sink = sink.unwrap_or("-"), "configured default sink written");
}

/// Streams moved to a non-default sink (mixer, `pactl move-sink-input`) carry `target.*` and would
/// keep playing there. Deleting the keys (never writing ours: WirePlumber would save it as the
/// app's target) makes them follow the default at once and drops the saved target.
fn unpin(s: &Session) {
    let Some((_, metadata, _)) = &s.metadata else { return };
    let mut released = 0;
    for id in &s.local.pinned {
        let Some(app) = s.local.app_streams.get(id) else { continue };
        for key in TARGET_KEYS {
            metadata.set_property(*id, key, None, None);
        }
        tracing::info!(
            component = "local-out",
            phase = "unpin",
            stream = id,
            app = app.as_str(),
            "app stream follows the default again"
        );
        released += 1;
    }
    tracing::info!(component = "local-out", phase = "unpin", released, "pinned app streams checked");
}

/// Wakes the engine loop at a requested moment (the 3 s grace, restore and shutdown deadlines).
/// A pipewire-rs timer borrows its loop, so engine state that outlives the loop cannot own one;
/// one thread per engine instead, ending when the engine drops.
struct Alarm {
    tx: mpsc::Sender<Instant>,
    armed: Option<Instant>,
}

impl Alarm {
    fn spawn(wake: AudioSender) -> Self {
        let (tx, rx) = mpsc::channel::<Instant>();
        let spawned = std::thread::Builder::new().name("audio-alarm".into()).spawn(move || {
            let mut next: Option<Instant> = None;
            loop {
                let got = match next {
                    None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                    Some(at) => rx.recv_timeout(at.saturating_duration_since(Instant::now())),
                };
                match got {
                    Ok(at) => next = Some(next.map_or(at, |n| n.min(at))),
                    Err(RecvTimeoutError::Timeout) => {
                        next = None;
                        if wake.send(AudioMsg::Wake).is_err() {
                            break;
                        }
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        });
        if let Err(e) = spawned {
            // The 2 s tick still re-runs the policy, just less punctually.
            tracing::warn!(component = "local-out", reason = %e, "alarm thread unavailable");
        }
        Self { tx, armed: None }
    }

    /// Wakes the loop at `at`; an earlier pending wake covers it.
    fn at(&mut self, at: Instant, now: Instant) {
        if self.armed.is_some_and(|a| a > now && a <= at) {
            return;
        }
        self.armed = Some(at);
        let _ = self.tx.send(at);
    }
}
