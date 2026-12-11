//! PipeWire shell of the «Только на телефоне» mode (local mute): owns the `audiobridge_out` null
//! sink, writes `default.configured.audio.sink`, binds app playback streams for their full
//! properties, deletes their `target.*` pins and runs `local_policy` plans in order. Phases (the
//! `phase` log field): create → set-default → unpin → restore → destroy.
//! Decides nothing itself (`local_policy` and `local_streams` do) and never touches hardware
//! sinks' volume or mute (the PC volume control does, through `mod.rs`). Proxy callbacks of our
//! sink go through the engine channel, so the proxy is never dropped inside its own callback.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use pipewire as pw;
use pw::node::{Node, NodeListener};
use pw::properties::{properties, PropertiesBox};
use pw::proxy::{ProxyListener, ProxyT};
use pw::registry::GlobalObject;

use super::graph::node_name_json;
use super::local_policy::{Action, DestroyReason, GraphStatus, Inputs, LocalMuteState, LocalPolicy, Observed};
use super::local_streams::{classify, names_ours, StreamKind, Streams, TargetKey, Unpin};
use super::{AudioMsg, AudioSender, Ctx, Engine, Ev, Session};

/// `node.name` of the silent output that apps play to while the mode is active.
pub const LOCAL_SINK_NAME: &str = "audiobridge_out";
/// What mixers and the output menu show for it (same style as the virtual mic).
pub const LOCAL_SINK_DESC: &str = "AudioBridge: только телефон";
/// The metadata key the mode writes.
pub const CONFIGURED_SINK: &str = "default.configured.audio.sink";
/// How long shutdown waits for restore → destroy before quitting anyway (covers the policy's
/// release timeout).
const STOP_WAIT: Duration = Duration::from_secs(2);
/// A second server-side removal within this time waits for the tick instead of re-creating.
const RECREATE_GAP: Duration = Duration::from_secs(2);

/// Our sink's proxy events, delivered through the engine channel.
#[derive(Debug)]
pub enum SinkEvent {
    /// The server bound the proxy to this global id.
    Bound(u32),
    /// The server removed the node (another client destroyed it).
    Removed,
    Failed(String),
}

/// Engine-lifetime part of the mode: survives PipeWire reconnects.
pub(super) struct LocalCtl {
    policy: LocalPolicy,
    alarm: Alarm,
    /// Where our sink's proxy events go (the engine channel).
    events: AudioSender,
    reported: Option<LocalMuteState>,
    /// Shutdown requested: finish restore → destroy, but quit by this moment regardless.
    stop_by: Option<Instant>,
}

impl LocalCtl {
    pub fn new(wake: AudioSender) -> Self {
        Self {
            policy: LocalPolicy::default(),
            alarm: Alarm::spawn(wake.clone()),
            events: wake,
            reported: None,
            stop_by: None,
        }
    }

    /// The remembered user playback device (settings), a restore target after a crash.
    pub fn remember(&mut self, sink: Option<String>) {
        self.policy.remember(sink);
    }

    /// A `default.configured.audio.sink` event (our echoes are told apart from the user's choice).
    pub fn configured_event(&mut self, value: Option<&str>) {
        self.policy.configured_event(value);
    }

    /// The `default` metadata object is new: pending writes went with the old one.
    pub fn metadata_reset(&mut self) {
        self.policy.graph_reset();
    }

    /// The real sink the PC volume reads and writes (see [`LocalPolicy::volume_sink`]).
    pub fn volume_sink<'a>(&'a self, effective: Option<&'a str>, real: &[&'a str]) -> Option<&'a str> {
        self.policy.volume_sink(effective, real)
    }

    pub fn stop(&mut self) {
        self.stop_by.get_or_insert(Instant::now() + STOP_WAIT);
    }

    /// The alarm fired: a new deadline may be armed.
    pub fn woke(&mut self) {
        self.alarm.armed = None;
    }
}

/// Session-lifetime part: our node and the app streams.
#[derive(Default)]
pub(super) struct LocalOut {
    sink: Option<LocalSink>,
    generation: u64,
    failed: bool,
    last_removed: Option<Instant>,
    /// `audiobridge_out` globals: id → `object.serial` (what `target.object` values name).
    out_globals: HashMap<u32, Option<String>>,
    streams: Streams,
    /// Bound `Stream/Output/Audio` nodes (full properties); dropped with their global.
    stream_nodes: HashMap<u32, StreamNode>,
    /// Our nodes' global ids after we destroyed them, each until the registry drops it: the
    /// registry cache may still name one the default, and nothing may bind to a dying node.
    destroying: HashSet<u32>,
    /// The policy asked to re-read the `default` metadata (a write's echo never came).
    resync: bool,
}

/// The null sink proxy; the listener drops before the proxy. No `object.linger`: the node dies
/// with the proxy and with our connection (crash, `kill -9`).
struct LocalSink {
    _listener: ProxyListener,
    _node: Node,
    generation: u64,
    bound: Option<u32>,
}

struct StreamNode {
    _listener: NodeListener,
    _node: Node,
}

impl LocalOut {
    /// Our node's global id once the registry lists it.
    fn present_id(&self) -> Option<u32> {
        self.sink.as_ref()?.bound.filter(|id| self.out_globals.contains_key(id))
    }

    pub fn removed(&mut self, id: u32) {
        self.destroying.remove(&id);
        self.out_globals.remove(&id);
        self.streams.removed(id);
        self.stream_nodes.remove(&id);
    }

    /// The `default` metadata object was replaced: its stream targets are re-enumerated.
    pub fn metadata_reset(&mut self) {
        self.streams.clear_targets();
    }

    /// Our destroyed node, still listed by the registry: never to be bound again.
    pub fn destroying(&self, id: u32) -> bool {
        self.destroying.contains(&id)
    }

    /// Whether the policy asked to re-read the `default` metadata; the request is consumed.
    pub fn take_resync(&mut self) -> bool {
        std::mem::take(&mut self.resync)
    }

    /// Every key of metadata subject `id` was cleared at once.
    pub fn subject_cleared(&mut self, id: u32) {
        self.streams.clear_subject(id);
    }

    pub fn target_changed(&mut self, id: u32, key: &str, value: Option<&str>) {
        if let Some(key) = TargetKey::parse(key) {
            self.streams.target(id, key, value);
        }
    }

    pub fn stream_classified(&mut self, id: u32, kind: StreamKind) {
        if let StreamKind::App { name, self_target: Some(target) } = &kind {
            tracing::info!(
                component = "local-out",
                stream = id,
                app = name.as_str(),
                target = target.as_str(),
                "stream sets its own target in its properties; local mute can't move it"
            );
        }
        self.streams.classified(id, kind);
    }

    /// Our sink is gone (create error or removed by the server); re-created at once the first
    /// time, after the next tick if it keeps happening.
    fn lost_sink(&mut self, reason: &str) {
        let now = Instant::now();
        let again = self.last_removed.is_some_and(|t| now < t + RECREATE_GAP);
        self.last_removed = Some(now);
        self.sink = None;
        self.failed = again;
        tracing::warn!(
            component = "local-out",
            phase = "create",
            sink = LOCAL_SINK_NAME,
            reason,
            retry = if again { "next tick" } else { "now" },
            "null sink lost"
        );
    }

    /// Periodic retry after a failed creation.
    pub fn retry(&mut self) {
        self.failed = false;
    }
}

/// A node global: remembers our sink's ids, binds app playback streams for their properties.
pub(super) fn node_global(s: &mut Session, obj: &GlobalObject<PropertiesBox>, ctx: &Rc<Ctx>) {
    let get = |k: &str| obj.props.as_ref().and_then(|p| p.get(k));
    if get("node.name") == Some(LOCAL_SINK_NAME) {
        s.local.out_globals.insert(obj.id, get("object.serial").map(str::to_owned));
    }
    if get("media.class") != Some("Stream/Output/Audio") {
        return;
    }
    let node: Node = match s.registry.bind(obj) {
        Ok(node) => node,
        Err(e) => {
            tracing::warn!(component = "local-out", stream = obj.id, reason = %e, "binding a playback stream");
            return;
        }
    };
    let id = obj.id;
    let post = ctx.poster();
    let listener = node
        .add_listener_local()
        .info(move |info| {
            if let Some(props) = info.props() {
                post(Ev::StreamInfo(id, classify(|k| props.get(k))));
            }
        })
        .register();
    s.local.streams.added(id);
    s.local.stream_nodes.insert(id, StreamNode { _listener: listener, _node: node });
}

/// An event of our sink's proxy (from the engine channel, never inside the proxy's callback).
pub(super) fn sink_event(s: &mut Session, generation: u64, event: SinkEvent) {
    let Some(sink) = s.local.sink.as_mut().filter(|k| k.generation == generation) else { return };
    match event {
        SinkEvent::Bound(id) => sink.bound = Some(id),
        SinkEvent::Removed => s.local.lost_sink("removed by the server"),
        SinkEvent::Failed(reason) => s.local.lost_sink(&reason),
    }
}

/// PipeWire is gone: our node and every pending write with it. The UI must not keep claiming
/// silence it can no longer guarantee.
pub(super) fn connection_lost(engine: &mut Engine) {
    engine.local.policy.graph_reset();
    let state = if engine.desired.local_mute { LocalMuteState::Unavailable } else { LocalMuteState::Off };
    report(engine, state);
}

/// One policy step against the current graph. Returns true when nothing is left to undo during
/// shutdown (or its deadline passed), so the loop may quit.
pub(super) fn step(engine: &mut Engine, s: &mut Session) -> bool {
    let now = Instant::now();
    if engine.shutdown && s.metadata.is_none() {
        // Defaults unknown (WirePlumber gone): nothing can be restored here; the service's
        // one-shot recovery tries again.
        s.local.sink = None;
        return true;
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
        apply(action, s, &engine.local.events);
    }
    if plan.unpin {
        unpin(s);
    } else {
        s.local.streams.rearm();
    }
    report(engine, plan.state);
    if let Some(at) = plan.wake_at.into_iter().chain(engine.local.stop_by).min() {
        engine.local.alarm.at(at, now);
    }
    let settled = engine.local.policy.settled(&observe(s, &[]), now);
    engine.shutdown && (settled || engine.local.stop_by.is_some_and(|t| now >= t))
}

fn report(engine: &mut Engine, state: LocalMuteState) {
    if engine.local.reported != Some(state) {
        tracing::info!(component = "local-out", state = ?state, "local mute state");
        (engine.hooks.on_local_mute)(state);
        engine.local.reported = Some(state);
    }
}

fn observe<'a>(s: &'a Session, real: &'a [&'a str]) -> Observed<'a> {
    let present = s.local.present_id();
    let graph = match (&s.metadata, s.ready_since) {
        (None, _) => GraphStatus::NoMetadata,
        (Some(_), None) => GraphStatus::Syncing,
        (Some(_), Some(at)) => GraphStatus::Ready(at),
    };
    Observed {
        graph,
        configured: s.graph.defaults.configured_sink.as_deref(),
        effective: s.graph.defaults.sink.as_deref(),
        sink_held: s.local.sink.is_some(),
        sink_present: present.is_some(),
        sink_failed: s.local.failed,
        sink_in_use: present.is_some_and(|id| s.graph.link_sources(id).any(|src| s.local.streams.contains(src))),
        real_sinks: real,
    }
}

fn apply(action: Action, s: &mut Session, events: &AudioSender) {
    match action {
        Action::CreateSink => create(s, events),
        Action::WriteDefault { sink, attempt } => write_configured(s, sink.as_deref(), attempt),
        Action::Resync => {
            tracing::warn!(component = "local-out", reason = "no echo", "re-reading the default metadata");
            s.local.resync = true;
        }
        Action::DestroySink(reason) => {
            // A proxy bound to our node (the volume watch while it was the default) goes first:
            // destroying the node destroys that binding server-side, and a later destroy of it
            // in the same batch would be answered with an "unknown resource" error.
            if s.sink.as_ref().is_some_and(|w| Some(w.id) == s.local.present_id()) {
                s.sink = None;
            }
            if let Some(id) = s.local.present_id() {
                s.local.destroying.insert(id);
            }
            if s.local.sink.take().is_some() {
                let (reason, message) = match reason {
                    DestroyReason::Released => ("released", "null sink destroyed: default and app links left it"),
                    DestroyReason::Timeout => ("timeout", "null sink destroyed anyway: release not confirmed in time"),
                };
                tracing::info!(component = "local-out", phase = "destroy", sink = LOCAL_SINK_NAME, reason, "{message}");
            }
        }
    }
}

fn create(s: &mut Session, events: &AudioSender) {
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
        // The monitor (what the loopback sends to the phone) stays at unity whatever this sink's
        // volume/mute: volume keys and the panel act on the default sink, and they must neither
        // fade nor silence the phone. The PC volume controls the real output instead
        // (`LocalPolicy::volume_sink`). Measured on PipeWire 1.6.12: `false` keeps the monitor at
        // full level at volume 0 and muted; `true` scales and silences it.
        "monitor.channel-volumes" => "false",
        // Only our explicit choice makes it the default, never WirePlumber's own fallback.
        "priority.session" => "0",
        "device.icon-name" => "phone",
    };
    let node = match s.core.create_object::<Node>("adapter", &props) {
        Ok(node) => node,
        Err(e) => {
            s.local.sink = None;
            s.local.failed = true;
            tracing::warn!(component = "local-out", phase = "create", sink = LOCAL_SINK_NAME, reason = %e, "null sink failed; retrying on the next tick");
            return;
        }
    };
    s.local.generation += 1;
    let generation = s.local.generation;
    let send = |events: &AudioSender| {
        let events = events.clone();
        move |event| {
            let _ = events.send(AudioMsg::LocalSink(generation, event));
        }
    };
    let (bound, removed, failed) = (send(events), send(events), send(events));
    let listener = node
        .upcast_ref()
        .add_listener_local()
        .bound(move |id| bound(SinkEvent::Bound(id)))
        .removed(move || removed(SinkEvent::Removed))
        .error(move |_seq, res, message| failed(SinkEvent::Failed(format!("{message} ({res})"))))
        .register();
    tracing::info!(component = "local-out", phase = "create", sink = LOCAL_SINK_NAME, "null sink requested");
    s.local.sink = Some(LocalSink { _listener: listener, _node: node, generation, bound: None });
}

fn write_configured(s: &Session, sink: Option<&str>, attempt: u32) {
    let phase = if sink == Some(LOCAL_SINK_NAME) { "set-default" } else { "restore" };
    let Some((_, metadata, _)) = &s.metadata else {
        tracing::warn!(component = "local-out", phase, reason = "no default metadata", "default sink unchanged");
        return;
    };
    match sink {
        Some(name) => metadata.set_property(0, CONFIGURED_SINK, Some("Spa:String:JSON"), Some(&node_name_json(name))),
        None => metadata.set_property(0, CONFIGURED_SINK, None, None),
    }
    if attempt == 0 {
        tracing::info!(component = "local-out", phase, sink = sink.unwrap_or("-"), "configured default sink written");
    } else {
        tracing::warn!(
            component = "local-out",
            phase,
            sink = sink.unwrap_or("-"),
            attempt,
            reason = "no echo",
            "configured default sink written again"
        );
    }
}

/// Streams pinned to another sink (mixer moves, `pactl move-sink-input`, targets WirePlumber
/// restores for a newly opened app) would keep playing there. Deleting the keys (never writing
/// ours: WirePlumber would save it as the app's target) makes them follow the default at once
/// and drops the saved target. Runs on every step of a confirmed activation.
fn unpin(s: &mut Session) {
    let Some((_, metadata, _)) = &s.metadata else { return };
    let local = &mut s.local;
    let ours = &local.out_globals;
    let steps = local.streams.unpin(|key, v| names_ours(key, v, ours.iter().map(|(id, serial)| (*id, serial.as_deref()))));
    for step in steps {
        match step {
            Unpin::Delete { id, app, key, value } => {
                metadata.set_property(id, key.as_str(), None, None);
                tracing::info!(
                    component = "local-out",
                    phase = "unpin",
                    stream = id,
                    app = app.as_str(),
                    key = key.as_str(),
                    target = value.as_str(),
                    "app stream follows the default again"
                );
            }
            Unpin::GiveUp { id, app } => tracing::warn!(
                component = "local-out",
                phase = "unpin",
                stream = id,
                app = app.as_str(),
                reason = "pinned again repeatedly",
                "app stream left where it is"
            ),
        }
    }
}

/// Wakes the engine loop at a requested moment (the 3 s grace, write retries, release and
/// shutdown deadlines). A pipewire-rs timer borrows its loop, so engine state that outlives the
/// loop cannot own one; one thread per engine instead, ending when the engine drops.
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
