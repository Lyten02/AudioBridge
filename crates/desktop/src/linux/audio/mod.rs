//! Audio engine (Linux): one thread runs a PipeWire main loop. It keeps the virtual microphone
//! node alive, captures the default sink's monitor while the phone wants PC audio, follows the
//! PC output's volume (the default sink: while local mute holds, our `audiobridge_out`), scales
//! the phone's stream by it (`volume::capture_gain`), runs the «Только на телефоне» mode (`local_out` +
//! `local_policy`), and reports devices, mic demand, volume and that mode through [`Hooks`].
//! Every input is an event (registry, metadata, params, stream states, commands); nothing is
//! polled.
//! If PipeWire goes away the engine reconnects every [`RETRY`].

mod graph;
mod local_out;
mod local_policy;
mod local_streams;
mod oneshot;
mod streams;
mod volume;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use audiobridge_core::audio::{CaptureHandle, PlayoutHandle};
use audiobridge_core::session::Volume;
use pipewire as pw;
use pw::core::CoreRc;
use pw::link::{Link, LinkListener, LinkState};
use pw::metadata::{Metadata, MetadataListener};
use pw::node::{Node, NodeListener};
use pw::properties::{properties, PropertiesBox};
use pw::registry::{GlobalObject, RegistryRc};
use pw::spa::param::ParamType;
use pw::stream::StreamState;
use pw::types::ObjectType;

pub use crate::endpoints::DeviceSummary;
use crate::endpoints::DefaultKind;

use self::graph::Graph;
use self::local_out::{LocalCtl, LocalOut, SinkEvent, LOCAL_SINK_NAME};
pub use self::local_policy::LocalMuteState;
use self::streams::{Capture, CaptureSlot, MicSlot, VirtualMic};
use self::volume::{PropsUpdate, SinkProps, VolumeWriter};

/// `node.name` of the virtual microphone (the Linux counterpart of VB-CABLE's "CABLE Output").
pub const MIC_NODE_NAME: &str = "audiobridge_mic";
/// The loopback stream that captures the default sink's monitor for the phone.
pub const CAPTURE_NODE_NAME: &str = "audiobridge_capture";
/// What mixers and apps show for it.
pub const MIC_NODE_DESCRIPTION: &str = "AudioBridge: микрофон телефона";

/// What the session wants from the audio side, derived from `Status`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Desired {
    pub connected: bool,
    pub pc_audio: bool,
    pub mic_active: bool,
    /// Settings: «Только на телефоне» (PC audio goes to the phone only, the speakers stay silent).
    pub local_mute: bool,
}

pub enum AudioMsg {
    Desired(Desired),
    /// Report the device landscape again (e.g. after the default device was switched).
    DevicesChanged,
    /// Set the default playback device's volume, percent.
    SetVolume(u8),
    /// Mute/unmute the default playback device.
    SetMute(bool),
    /// The remembered user playback device (settings): where local mute restores the default.
    LastRender(Option<String>),
    /// Internal: a local-mute deadline (grace, write retry, release, shutdown) is due.
    Wake,
    /// Internal: an event of local mute's own sink proxy (its generation, the event), delivered
    /// through the channel so the proxy is never dropped inside its own callback.
    LocalSink(u64, SinkEvent),
    Shutdown,
}

/// Sender half of the engine's command channel; wakes the PipeWire loop.
pub type AudioSender = pw::channel::Sender<AudioMsg>;

pub struct Hooks {
    pub on_devices: Box<dyn Fn(&DeviceSummary) + Send>,
    pub on_demand: Box<dyn Fn(bool) + Send>,
    /// Default playback device volume, called on change only (`None` without a default device).
    pub on_volume: Box<dyn Fn(Option<Volume>) + Send>,
    /// «Только на телефоне» state, called on change only.
    pub on_local_mute: Box<dyn Fn(LocalMuteState) + Send>,
    /// Names of the apps recording the virtual mic, called on change only.
    pub on_mic_users: Box<dyn Fn(Vec<String>) + Send>,
}

const RETRY: Duration = Duration::from_secs(2);

/// The current device landscape, read now through a short-lived PipeWire connection.
pub fn current_devices() -> Option<DeviceSummary> {
    match oneshot::current_devices() {
        Ok(d) => Some(d),
        Err(e) => {
            tracing::warn!("reading audio devices: {e:#}");
            None
        }
    }
}

/// Makes the node `id` (a `node.name`) the default playback or recording device.
pub fn set_default_endpoint(id: &str, kind: DefaultKind) -> Result<()> {
    oneshot::set_default(id, kind)
}

/// Crash recovery of «Только на телефоне» while the engine is down: if the configured default
/// sink still names our (absent) `audiobridge_out`, point it at a real sink (`remembered` first)
/// or clear it. A configured default that isn't ours is never touched. One attempt; returns
/// false when the defaults couldn't be read (no `default` metadata yet, PipeWire not answering).
pub fn undo_local_mute_default(remembered: Option<&str>) -> bool {
    match oneshot::undo_local_default(remembered) {
        Ok(oneshot::LocalUndo::NotOurs) => true,
        Ok(oneshot::LocalUndo::MetadataUnavailable) => {
            tracing::info!(component = "local-out", phase = "recover", reason = "no default metadata yet", "configured default sink unknown");
            false
        }
        Ok(oneshot::LocalUndo::Restored(sink)) => {
            tracing::info!(component = "local-out", phase = "recover", sink = sink.as_str(), "configured default sink restored");
            true
        }
        Ok(oneshot::LocalUndo::Cleared) => {
            tracing::warn!(component = "local-out", phase = "recover", reason = "no real sink", "configured default sink cleared");
            true
        }
        Err(e) => {
            tracing::warn!(component = "local-out", phase = "recover", reason = %e, "configured default sink left as is");
            false
        }
    }
}

/// Delays of the start-up recovery's further attempts: WirePlumber may announce the `default`
/// metadata a few seconds after PipeWire answers.
const RECOVER_RETRIES: [Duration; 3] = [Duration::from_secs(1), Duration::from_secs(2), Duration::from_secs(4)];

/// [`undo_local_mute_default`] in the background at start-up with the service off, asked again
/// while the defaults are still unknown and `keep()` holds. Every attempt re-reads the configured
/// default, so a pick the user made meanwhile is left alone.
/// [`Recovery::cancel`] must run before the engine starts: a later attempt would take its takeover
/// for a crash leftover.
pub fn recover_local_mute_default(remembered: Option<String>, keep: impl Fn() -> bool + Send + 'static) -> Option<Recovery> {
    spawn_recovery(move || undo_local_mute_default(remembered.as_deref()), keep)
}

/// The background recovery; [`Recovery::cancel`] stops it and waits for it to end.
pub struct Recovery {
    cancelled: Arc<AtomicBool>,
    wake: std::sync::mpsc::Sender<()>,
    join: JoinHandle<()>,
}

impl Recovery {
    /// Interrupts the pause between attempts and waits out an attempt in flight.
    pub fn cancel(self) {
        self.cancelled.store(true, Ordering::SeqCst);
        let _ = self.wake.send(());
        let _ = self.join.join();
    }
}

fn spawn_recovery(attempt: impl FnMut() -> bool + Send + 'static, keep: impl Fn() -> bool + Send + 'static) -> Option<Recovery> {
    let cancelled = Arc::new(AtomicBool::new(false));
    let (wake, woken) = std::sync::mpsc::channel::<()>();
    let flag = cancelled.clone();
    let spawned = std::thread::Builder::new().name("local-recover".into()).spawn(move || {
        let sleep = |delay| {
            let _ = woken.recv_timeout(delay);
        };
        retry_recovery(attempt, sleep, || !flag.load(Ordering::SeqCst) && keep());
    });
    match spawned {
        Ok(join) => Some(Recovery { cancelled, wake, join }),
        Err(e) => {
            tracing::warn!(component = "local-out", phase = "recover", reason = %e, "recovery thread unavailable");
            None
        }
    }
}

/// Runs `attempt` until it settles, at most once more per [`RECOVER_RETRIES`] delay. Returns
/// whether it settled.
fn retry_recovery(mut attempt: impl FnMut() -> bool, mut sleep: impl FnMut(Duration), keep: impl Fn() -> bool) -> bool {
    if !keep() {
        return false;
    }
    if attempt() {
        return true;
    }
    for delay in RECOVER_RETRIES {
        sleep(delay);
        if !keep() {
            return false;
        }
        if attempt() {
            return true;
        }
    }
    tracing::warn!(component = "local-out", phase = "recover", "configured default sink still unknown; giving up");
    false
}

pub struct AudioEngine {
    tx: AudioSender,
    stop: Arc<AtomicBool>,
    join: JoinHandle<()>,
}

impl AudioEngine {
    pub fn spawn(capture: CaptureHandle, playout: PlayoutHandle, hooks: Hooks) -> std::io::Result<Self> {
        let (tx, rx) = pw::channel::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = stop.clone();
        let join = std::thread::Builder::new()
            .name("audio-supervisor".into())
            .spawn({
                let wake = tx.clone();
                move || supervise(rx, wake, &thread_stop, capture, playout, hooks)
            })?;
        Ok(Self { tx, stop, join })
    }

    pub fn sender(&self) -> AudioSender {
        self.tx.clone()
    }

    pub fn shutdown(self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.tx.send(AudioMsg::Shutdown);
        let _ = self.join.join();
    }
}

fn supervise(
    mut rx: pw::channel::Receiver<AudioMsg>,
    wake: AudioSender,
    stop: &AtomicBool,
    capture: CaptureHandle,
    playout: PlayoutHandle,
    hooks: Hooks,
) {
    pw::init();
    let mut engine = Engine {
        hooks,
        capture_slot: Arc::new(Mutex::new(Some(capture))),
        mic_slot: Arc::new(Mutex::new(Some(playout))),
        capture_gain: Arc::new(AtomicU32::new(1.0f32.to_bits())),
        writer: VolumeWriter::spawn(),
        desired: Desired::default(),
        reported_devices: None,
        reported_volume: None,
        demand: false,
        reported_demand: None,
        mic_users: Vec::new(),
        shutdown: false,
        local: LocalCtl::new(wake),
    };
    let mut failures = 0u32;
    while !stop.load(Ordering::SeqCst) {
        let (back, back_rx, outcome) = run_session(engine, rx);
        engine = back;
        rx = back_rx;
        match outcome {
            Ok(()) => break,
            Err(e) => {
                // first failure loud, the retries quiet (PipeWire may simply not run yet)
                if failures == 0 {
                    tracing::warn!("PipeWire: {e:#}; retrying every {RETRY:?}");
                } else {
                    tracing::debug!("PipeWire: {e:#}");
                }
                failures = failures.saturating_add(1);
                engine.disconnected();
            }
        }
        let deadline = Instant::now() + RETRY;
        while Instant::now() < deadline && !stop.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// State that outlives PipeWire connections.
struct Engine {
    hooks: Hooks,
    capture_slot: CaptureSlot,
    mic_slot: MicSlot,
    /// Gain the loopback applies (`f32` bits), see [`volume::capture_gain`].
    capture_gain: Arc<AtomicU32>,
    writer: VolumeWriter,
    desired: Desired,
    reported_devices: Option<DeviceSummary>,
    reported_volume: Option<Option<Volume>>,
    /// Something records from the virtual mic.
    demand: bool,
    reported_demand: Option<bool>,
    /// Who does, as last reported.
    mic_users: Vec<String>,
    shutdown: bool,
    local: LocalCtl,
}

impl Engine {
    /// PipeWire went away: the virtual mic is gone with it, and so are the volume and local mute.
    fn disconnected(&mut self) {
        self.demand = false;
        self.writer.invalidate();
        local_out::connection_lost(self);
        self.report(None);
        self.report_mic_users(Vec::new());
    }

    fn report_mic_users(&mut self, users: Vec<String>) {
        if self.mic_users != users {
            (self.hooks.on_mic_users)(users.clone());
            self.mic_users = users;
        }
    }

    fn report(&mut self, volume: Option<Volume>) {
        if self.reported_volume != Some(volume) {
            tracing::debug!("playback volume: {volume:?}");
            (self.hooks.on_volume)(volume);
            self.reported_volume = Some(volume);
        }
        // The server retains demand for the next Welcome, even while disconnected.
        // Closing the last reader offline must clear it before a phone reconnects.
        if self.reported_demand != Some(self.demand) {
            tracing::info!("mic demand: {}", self.demand);
            (self.hooks.on_demand)(self.demand);
            self.reported_demand = Some(self.demand);
        }
    }
}

/// The default sink (the PC volume control's target; while local mute holds, our
/// `audiobridge_out`), bound to follow its `Props` (volume, mute).
struct SinkWatch {
    id: u32,
    /// Our `audiobridge_out`: its monitor always carries its volume.
    is_local_out: bool,
    /// Everything its `Props` reported so far, each field kept on its own.
    props: SinkProps,
    _listener: NodeListener,
    _node: Node,
}

/// A graph link and its event subscription; listener drops before the proxy.
struct LinkWatch {
    _listener: LinkListener,
    _link: Link,
}

/// Objects of one PipeWire connection.
struct Session {
    mainloop: pw::main_loop::MainLoopWeak,
    core: CoreRc,
    registry: RegistryRc,
    graph: Graph,
    links: HashMap<u32, LinkWatch>,
    /// Audio device node globals, to bind the default sink when it becomes the default.
    globals: HashMap<u32, GlobalObject<PropertiesBox>>,
    metadata: Option<(u32, Metadata, MetadataListener)>,
    /// The `default` metadata global, to bind it afresh on a resync.
    metadata_global: Option<GlobalObject<PropertiesBox>>,
    sink: Option<SinkWatch>,
    capture: Option<Capture>,
    capture_failed: bool,
    mic: Option<VirtualMic>,
    mic_failed: bool,
    mic_streaming: bool,
    local: LocalOut,
    lost: Option<String>,
    /// The latest `core.sync` the graph snapshot waits for (initial registry, new metadata).
    pending_sync: Option<i32>,
    /// Registry and `default` metadata fully enumerated since then.
    ready_since: Option<Instant>,
}

enum Ev {
    Global(GlobalObject<PropertiesBox>),
    Removed(u32),
    LinkActive(u32, bool),
    Meta(String, Option<String>),
    /// Every key of this metadata subject was cleared at once (`(subject, NULL, NULL, NULL)`).
    MetaCleared(u32),
    /// `target.object`/`target.node` (the key) of a stream node in the `default` metadata.
    StreamTarget(u32, String, Option<String>),
    /// Full properties of a playback stream arrived.
    StreamInfo(u32, local_streams::StreamKind),
    /// A `core.sync` round trip completed.
    Synced(i32),
    Props(u32, PropsUpdate),
    MicState(StreamState),
    CaptureState(StreamState),
    Msg(AudioMsg),
    Lost(String),
    /// Periodic: retry streams that failed to connect.
    Tick,
}

struct Inner {
    engine: Engine,
    session: Session,
}

/// Every callback posts an event; the first one drains the queue and applies the result. Events
/// posted while draining (stream callbacks fire synchronously from `connect`) are queued, so
/// nothing is ever borrowed twice.
struct Ctx {
    queue: RefCell<VecDeque<Ev>>,
    pumping: Cell<bool>,
    inner: RefCell<Inner>,
}

impl Ctx {
    fn post(self: &Rc<Self>, ev: Ev) {
        self.queue.borrow_mut().push_back(ev);
        if self.pumping.replace(true) {
            return;
        }
        loop {
            loop {
                let next = self.queue.borrow_mut().pop_front();
                let Some(ev) = next else { break };
                self.inner.borrow_mut().handle(ev, self);
            }
            self.inner.borrow_mut().refresh(self);
            if self.queue.borrow().is_empty() {
                break;
            }
        }
        self.pumping.set(false);
    }

    fn poster(self: &Rc<Self>) -> impl Fn(Ev) + Clone + 'static {
        let weak = Rc::downgrade(self);
        move |ev| {
            if let Some(ctx) = weak.upgrade() {
                ctx.post(ev);
            }
        }
    }
}

type Back = (Engine, pw::channel::Receiver<AudioMsg>, Result<()>);

/// Runs one PipeWire connection until shutdown (`Ok`) or until it fails or is lost (`Err`).
fn run_session(engine: Engine, rx: pw::channel::Receiver<AudioMsg>) -> Back {
    let setup = || -> Result<_> {
        let mainloop = pw::main_loop::MainLoopRc::new(None).context("main loop")?;
        let context = pw::context::ContextRc::new(
            &mainloop,
            Some(properties! {
                *pw::keys::APP_NAME => "AudioBridge",
                "application.icon-name" => "audiobridge",
            }),
        )
        .context("context")?;
        let core = context.connect_rc(None).context("connecting (is PipeWire running?)")?;
        let registry = core.get_registry_rc().context("registry")?;
        Ok((mainloop, context, core, registry))
    };
    let (mainloop, context, core, registry) = match setup() {
        Ok(v) => v,
        Err(e) => return (engine, rx, Err(e)),
    };
    let session = Session {
        mainloop: mainloop.downgrade(),
        core: core.clone(),
        registry: registry.clone(),
        graph: Graph::default(),
        links: HashMap::new(),
        globals: HashMap::new(),
        metadata: None,
        metadata_global: None,
        sink: None,
        capture: None,
        capture_failed: false,
        mic: None,
        mic_failed: false,
        mic_streaming: false,
        local: LocalOut::default(),
        lost: None,
        pending_sync: None,
        ready_since: None,
    };
    let ctx = Rc::new(Ctx {
        queue: RefCell::new(VecDeque::new()),
        pumping: Cell::new(false),
        inner: RefCell::new(Inner { engine, session }),
    });
    tracing::info!("connected to PipeWire");

    let post = ctx.poster();
    let registry_listener = registry
        .add_listener_local()
        .global({
            let post = post.clone();
            move |obj| post(Ev::Global(obj.to_owned()))
        })
        .global_remove({
            let post = post.clone();
            move |id| post(Ev::Removed(id))
        })
        .register();
    let core_listener = core
        .add_listener_local()
        .done({
            let post = post.clone();
            move |id, seq| {
                if id == pw::core::PW_ID_CORE {
                    post(Ev::Synced(seq.seq()));
                }
            }
        })
        .error({
            let post = post.clone();
            move |id, _seq, res, message| {
                if id != pw::core::PW_ID_CORE {
                    return;
                }
                // The client library reports a dead connection as "connection error" (usually
                // EPIPE; `on_remote_data` in protocol-native). Other core errors answer single
                // requests (e.g. ENOENT for destroying an object the server already removed):
                // logged, never worth tearing the session down.
                let broken = std::io::Error::from_raw_os_error(-res).kind() == std::io::ErrorKind::BrokenPipe;
                if broken || message == "connection error" {
                    post(Ev::Lost(format!("connection lost ({res}): {message}")));
                } else {
                    tracing::warn!("PipeWire core error ({res}): {message}");
                }
            }
        })
        .register();
    let attached = rx.attach(mainloop.loop_(), {
        let post = post.clone();
        move |msg| post(Ev::Msg(msg))
    });
    let tick = mainloop.loop_().add_timer({
        let post = post.clone();
        move |_| post(Ev::Tick)
    });
    let _ = tick.update_timer(Some(RETRY), Some(RETRY));
    // The virtual mic exists for the whole connection.
    post(Ev::Tick);
    // Local mute decides nothing until this round trip has shown the whole registry.
    match core.sync(0) {
        Ok(seq) => ctx.inner.borrow_mut().session.pending_sync = Some(seq.seq()),
        Err(e) => tracing::warn!("PipeWire roundtrip: {e}"),
    }

    mainloop.run();

    let rx = attached.deattach();
    drop(tick);
    drop(core_listener);
    drop(registry_listener);
    drop(post);
    // Disconnecting streams fires their state callbacks synchronously: from here on posts only
    // queue (and are dropped with the queue) instead of re-entering `inner`.
    ctx.pumping.set(true);
    {
        // Streams disconnect first (their data-thread callbacks stop), then the proxies.
        let mut inner = ctx.inner.borrow_mut();
        inner.engine.writer.invalidate();
        let s = &mut inner.session;
        s.capture = None;
        s.mic = None;
        s.sink = None;
        s.metadata = None;
        s.local = LocalOut::default();
        s.links.clear();
    }
    let ctx = match Rc::try_unwrap(ctx) {
        Ok(ctx) => ctx,
        Err(_) => unreachable!("listeners only hold weak references"),
    };
    let Inner { engine, session } = ctx.inner.into_inner();
    let outcome = match (engine.shutdown, session.lost) {
        (true, _) => Ok(()),
        (false, Some(reason)) => Err(anyhow::anyhow!(reason)),
        (false, None) => Err(anyhow::anyhow!("main loop ended")),
    };
    drop(registry);
    drop(core);
    drop(context);
    drop(mainloop);
    (engine, rx, outcome)
}

impl Inner {
    fn handle(&mut self, ev: Ev, ctx: &Rc<Ctx>) {
        let (engine, s) = (&mut self.engine, &mut self.session);
        match ev {
            Ev::Global(obj) => {
                if s.global(obj, ctx) {
                    engine.local.metadata_reset();
                }
            }
            Ev::Removed(id) => {
                s.graph.remove(id);
                s.links.remove(&id);
                s.globals.remove(&id);
                s.local.removed(id);
                if s.sink.as_ref().is_some_and(|w| w.id == id) {
                    // Its id may be reused: requests still queued for it must not reach the next node.
                    engine.writer.invalidate();
                    s.sink = None;
                }
                if s.metadata.as_ref().is_some_and(|(mid, _, _)| *mid == id) {
                    tracing::warn!(component = "local-out", "default metadata removed");
                    s.metadata = None;
                    s.metadata_global = None;
                    s.metadata_reset();
                    engine.local.metadata_reset();
                }
            }
            Ev::LinkActive(id, active) => s.graph.set_link_active(id, active),
            Ev::Meta(key, value) => {
                s.graph.defaults.apply(&key, value.as_deref());
                if key == local_out::CONFIGURED_SINK {
                    let configured = s.graph.defaults.configured_sink.as_deref();
                    tracing::info!(component = "local-out", configured = configured.unwrap_or("-"), "configured default sink event");
                    engine.local.configured_event(configured);
                }
            }
            Ev::MetaCleared(0) => {
                tracing::info!(component = "local-out", "default metadata defaults cleared");
                s.graph.defaults = graph::Defaults::default();
                engine.local.configured_event(None);
            }
            Ev::MetaCleared(id) => s.local.subject_cleared(id),
            Ev::StreamTarget(id, key, value) => s.local.target_changed(id, &key, value.as_deref()),
            Ev::StreamInfo(id, kind) => s.local.stream_classified(id, kind),
            Ev::Synced(seq) => {
                if s.pending_sync == Some(seq) {
                    s.pending_sync = None;
                    s.ready_since = Some(Instant::now());
                }
            }
            Ev::Props(node, update) => {
                if let Some(w) = s.sink.as_mut().filter(|w| w.id == node) {
                    w.props.merge(update);
                }
            }
            Ev::MicState(state) => {
                tracing::debug!("virtual mic: {state:?}");
                if let StreamState::Error(e) = &state {
                    tracing::warn!("virtual mic failed: {e}; recreating in {RETRY:?}");
                    s.mic = None;
                    s.mic_failed = true;
                }
                s.mic_streaming = state == StreamState::Streaming;
            }
            Ev::CaptureState(state) => {
                tracing::debug!("loopback: {state:?}");
                match state {
                    StreamState::Streaming => tracing::info!("loopback started"),
                    StreamState::Error(e) => {
                        tracing::warn!("loopback failed: {e}; retrying in {RETRY:?}");
                        s.capture = None;
                        s.capture_failed = true;
                    }
                    _ => {}
                }
            }
            Ev::Msg(AudioMsg::Desired(d)) => engine.desired = d,
            Ev::Msg(AudioMsg::DevicesChanged) => engine.reported_devices = None,
            Ev::Msg(AudioMsg::SetVolume(level)) => match &s.sink {
                Some(w) => engine.writer.set_level(w.id, level),
                None => tracing::info!("volume request dropped: no default playback device"),
            },
            Ev::Msg(AudioMsg::SetMute(muted)) => match &s.sink {
                Some(w) => engine.writer.set_mute(w.id, muted),
                None => tracing::info!("mute request dropped: no default playback device"),
            },
            Ev::Msg(AudioMsg::LastRender(sink)) => engine.local.remember(sink),
            Ev::Msg(AudioMsg::Wake) => engine.local.woke(),
            Ev::Msg(AudioMsg::LocalSink(generation, event)) => local_out::sink_event(s, generation, event),
            // Quits from `refresh` once local mute is undone (restore before destroy).
            Ev::Msg(AudioMsg::Shutdown) => {
                engine.shutdown = true;
                engine.local.stop();
            }
            Ev::Lost(reason) => {
                // Before teardown: no queued write may reach a stale id meanwhile.
                engine.writer.invalidate();
                s.lost = Some(reason);
                s.quit();
            }
            Ev::Tick => {
                s.capture_failed = false;
                s.mic_failed = false;
                s.local.retry();
            }
        }
    }

    /// Binds the `default` metadata afresh when the policy asked: its initial values replace the
    /// cache and confirm (or not) writes whose echo was lost.
    fn resync(&mut self, ctx: &Rc<Ctx>) {
        let s = &mut self.session;
        if !s.local.take_resync() {
            return;
        }
        if let Some(obj) = s.metadata_global.take() {
            if s.global(obj, ctx) {
                self.engine.local.metadata_reset();
            }
        }
    }

    /// Brings streams, the volume watch and the reports in line with the current state.
    fn refresh(&mut self, ctx: &Rc<Ctx>) {
        let (engine, s) = (&mut self.engine, &mut self.session);
        if s.lost.is_some() {
            return;
        }
        if engine.shutdown {
            let done = local_out::step(engine, s);
            self.resync(ctx);
            if done {
                self.session.quit();
            }
            return;
        }
        let summary = s.graph.summary();
        if engine.reported_devices.as_ref() != Some(&summary) {
            tracing::info!("audio devices: {summary:?}");
            (engine.hooks.on_devices)(&summary);
            engine.reported_devices = Some(summary);
        }
        local_out::step(engine, s);
        self.resync(ctx);
        let (engine, s) = (&mut self.engine, &mut self.session);

        // Never bound: our node right after its destroy, still the default in the registry cache.
        let default_sink = s.graph.default_sink().map(|(id, _)| id).filter(|id| !s.local.destroying(*id));
        if s.sink.as_ref().map(|w| w.id) != default_sink {
            engine.writer.invalidate();
            let had = s.sink.take().is_some();
            s.sink = default_sink.and_then(|id| s.watch_sink(id, ctx));
            match &s.sink {
                Some(w) => {
                    let name = s.graph.nodes.get(&w.id).map_or("-", |n| n.name.as_str());
                    tracing::info!(sink = name, "PC volume follows this output");
                }
                None if had && default_sink.is_none() => tracing::info!(sink = "-", "PC volume follows this output"),
                None => {}
            }
        }

        if s.mic.is_none() && !s.mic_failed {
            let post = ctx.poster();
            match VirtualMic::connect(&s.core, engine.mic_slot.clone(), move |st| post(Ev::MicState(st))) {
                Ok(mic) => {
                    tracing::info!("virtual mic \"{MIC_NODE_NAME}\" created");
                    s.mic = Some(mic);
                }
                Err(e) => {
                    tracing::warn!("virtual mic: {e:#}; retrying in {RETRY:?}");
                    s.mic_failed = true;
                }
            }
        }

        let want_pc = engine.desired.connected && engine.desired.pc_audio && default_sink.is_some();
        if want_pc && s.capture.is_none() && !s.capture_failed {
            let post = ctx.poster();
            match Capture::connect(&s.core, engine.capture_slot.clone(), engine.capture_gain.clone(), move |st| post(Ev::CaptureState(st))) {
                Ok(c) => s.capture = Some(c),
                Err(e) => {
                    tracing::warn!("loopback: {e:#}; retrying in {RETRY:?}");
                    s.capture_failed = true;
                }
            }
        } else if !want_pc && s.capture.take().is_some() {
            tracing::info!("loopback stopped");
        }

        // PC volume × app volume reach the phone: scaled here unless the monitor already is.
        // Open only while the loopback reads the watched output alone and its `Props` are known:
        // no output, a new pre-fader one before its `Props`, or a relink still feeding the
        // previous output's monitor give silence, never a unity burst.
        let gain = s
            .sink
            .as_ref()
            .filter(|w| s.graph.capture_reads_only(w.id))
            .map_or(0.0, |w| w.props.gain(w.is_local_out));
        engine.capture_gain.store(gain.to_bits(), Ordering::Relaxed);
        engine.demand = s.graph.mic_demand(s.mic_streaming);
        let volume = s.sink.as_ref().and_then(|w| w.props.volume());
        engine.report(volume);
        engine.report_mic_users(if engine.demand { s.graph.mic_users() } else { Vec::new() });
    }
}

impl Session {
    fn quit(&self) {
        if let Some(l) = self.mainloop.upgrade() {
            l.quit();
        }
    }

    /// Records a global; returns true when it is a new `default` metadata object.
    fn global(&mut self, obj: GlobalObject<PropertiesBox>, ctx: &Rc<Ctx>) -> bool {
        let get = |k: &str| obj.props.as_ref().and_then(|p| p.get(k));
        match obj.type_ {
            ObjectType::Node => {
                local_out::node_global(self, &obj, ctx);
                let before = self.graph.nodes.len();
                self.graph.add_node(obj.id, get("node.name"), get("node.description"), get("media.class"));
                if get("media.class") == Some("Stream/Input/Audio") {
                    if let Some(app) = get("application.name").or_else(|| get("node.name")) {
                        self.graph.add_recorder(obj.id, app);
                    }
                }
                if self.graph.nodes.len() != before {
                    self.globals.insert(obj.id, obj);
                }
            }
            ObjectType::Link => {
                self.graph.add_link(obj.id, get("link.output.node"), get("link.input.node"));
                let link = match self.registry.bind::<Link, _>(&obj) {
                    Ok(link) => link,
                    Err(e) => {
                        tracing::warn!("binding graph link {}: {e}", obj.id);
                        return false;
                    }
                };
                let id = obj.id;
                let post = ctx.poster();
                let listener = link
                    .add_listener_local()
                    .info(move |info| post(Ev::LinkActive(id, matches!(info.state(), LinkState::Active))))
                    .register();
                self.links.insert(id, LinkWatch { _listener: listener, _link: link });
            }
            ObjectType::Metadata if get("metadata.name") == Some("default") => {
                let metadata = match self.registry.bind::<Metadata, _>(&obj) {
                    Ok(m) => m,
                    Err(e) => {
                        tracing::warn!("binding the default metadata: {e}");
                        // Kept for the next resync to try again.
                        self.metadata_global = Some(obj);
                        return false;
                    }
                };
                let post = ctx.poster();
                let listener = metadata
                    .add_listener_local()
                    .property(move |subject, key, _type, value| {
                        match (subject, key) {
                            (0, Some(key)) => post(Ev::Meta(key.to_owned(), value.map(str::to_owned))),
                            (subject, None) => post(Ev::MetaCleared(subject)),
                            (id, Some(key @ ("target.object" | "target.node"))) => {
                                post(Ev::StreamTarget(id, key.to_owned(), value.map(str::to_owned)))
                            }
                            _ => {}
                        }
                        0
                    })
                    .register();
                if self.metadata.is_some() {
                    tracing::warn!(component = "local-out", "default metadata replaced");
                }
                self.metadata = Some((obj.id, metadata, listener));
                self.metadata_global = Some(obj);
                // Its properties are being enumerated: decide nothing on the old ones meanwhile.
                self.metadata_reset();
                match self.core.sync(0) {
                    Ok(seq) => self.pending_sync = Some(seq.seq()),
                    Err(e) => tracing::warn!("PipeWire roundtrip: {e}"),
                }
                return true;
            }
            _ => {}
        }
        false
    }

    /// The `default` metadata object is new or gone: what it said is unknown until enumerated.
    fn metadata_reset(&mut self) {
        self.graph.defaults = graph::Defaults::default();
        self.local.metadata_reset();
        self.ready_since = None;
    }

    fn watch_sink(&self, id: u32, ctx: &Rc<Ctx>) -> Option<SinkWatch> {
        let global = self.globals.get(&id)?;
        let node: Node = match self.registry.bind(global) {
            Ok(n) => n,
            Err(e) => {
                tracing::warn!("binding the PC output for its volume: {e}");
                return None;
            }
        };
        let post = ctx.poster();
        let listener = node
            .add_listener_local()
            .param(move |_seq, param_id, _index, _next, pod| {
                if param_id == ParamType::Props {
                    if let Some(update) = pod.and_then(volume::parse_props) {
                        post(Ev::Props(id, update));
                    }
                }
            })
            .register();
        node.subscribe_params(&[ParamType::Props]);
        let is_local_out = self.graph.nodes.get(&id).is_some_and(|n| n.name == LOCAL_SINK_NAME);
        Some(SinkWatch { id, is_local_out, props: SinkProps::default(), _listener: listener, _node: node })
    }
}

#[cfg(test)]
mod recover_tests {
    use super::*;

    #[test]
    fn recovery_retries_while_the_defaults_are_unknown_then_stops() {
        // Unknown, unknown, then settled (restored, or the user's own pick found and left alone).
        let mut answers = [false, false, true].into_iter();
        let mut slept = Vec::new();
        assert!(retry_recovery(|| answers.next().unwrap(), |d| slept.push(d), || true));
        assert_eq!(slept, RECOVER_RETRIES[..2]);
        assert_eq!(answers.next(), None, "no attempt after it settled");

        let mut calls = 0;
        assert!(!retry_recovery(|| { calls += 1; false }, |_| {}, || true));
        assert_eq!(calls, 1 + RECOVER_RETRIES.len(), "bounded");

        // The service was switched on meanwhile: its engine takes over, no more one-shot writes.
        let mut calls = 0;
        assert!(!retry_recovery(|| { calls += 1; false }, |_| {}, || false));
        assert_eq!(calls, 0, "no attempt once the service is on");
    }

    #[test]
    fn cancelled_recovery_stops_before_its_next_attempt_and_is_joined() {
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = calls.clone();
        let recovery = spawn_recovery(
            move || {
                counted.fetch_add(1, Ordering::SeqCst);
                false
            },
            || true,
        )
        .unwrap();
        while calls.load(Ordering::SeqCst) == 0 {
            std::thread::yield_now();
        }
        let started = Instant::now();
        recovery.cancel();
        assert!(started.elapsed() < RECOVER_RETRIES[0], "the pause is interrupted");
        assert_eq!(calls.load(Ordering::SeqCst), 1, "no attempt after cancel returned");
    }
}
