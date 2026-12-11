//! Short-lived PipeWire connections for synchronous questions from the service thread: the
//! current device landscape, switching the default device, and undoing a local-mute default left
//! behind (also while the engine is down, e.g. restoring the user's microphone after AudioBridge
//! was switched off).

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use pipewire as pw;
use pw::metadata::{Metadata, MetadataListener};
use pw::properties::properties;
use pw::types::ObjectType;

use super::graph::{node_name_json, Graph};
use super::local_out::{CONFIGURED_SINK, LOCAL_SINK_NAME};
use super::local_policy::fallback_sink;
use super::MIC_NODE_NAME;
use crate::endpoints::DefaultKind;

const TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Default)]
struct State {
    graph: Graph,
    metadata: Option<(Metadata, MetadataListener)>,
    /// Roundtrips completed: 1 = all globals seen, 2 = bound metadata reported its properties.
    phase: u8,
    pending: Option<i32>,
    timed_out: bool,
}

/// Connects, collects nodes and the `default` metadata, runs `act` (which may write metadata),
/// flushes with one more roundtrip and disconnects.
fn with_graph<R>(act: impl FnOnce(&Graph, Option<&Metadata>) -> Result<R>) -> Result<R> {
    pw::init();
    let mainloop = pw::main_loop::MainLoopRc::new(None).context("PipeWire main loop")?;
    let context = pw::context::ContextRc::new(&mainloop, Some(properties! { *pw::keys::APP_NAME => "AudioBridge" }))
        .context("PipeWire context")?;
    let core = context.connect_rc(None).context("connecting to PipeWire (is it running?)")?;
    let registry = core.get_registry_rc().context("PipeWire registry")?;
    let state = Rc::new(RefCell::new(State::default()));

    let registry_listener = registry
        .add_listener_local()
        .global({
            let state = state.clone();
            let registry = registry.downgrade();
            move |obj| {
                let props = obj.props.as_ref();
                match obj.type_ {
                    ObjectType::Node => {
                        let get = |k| props.and_then(|p| p.get(k));
                        state.borrow_mut().graph.add_node(obj.id, get("node.name"), get("node.description"), get("media.class"));
                    }
                    ObjectType::Metadata if props.and_then(|p| p.get("metadata.name")) == Some("default") => {
                        let Some(registry) = registry.upgrade() else { return };
                        let Ok(metadata) = registry.bind::<Metadata, _>(obj) else { return };
                        let listener = metadata
                            .add_listener_local()
                            .property({
                                let state = state.clone();
                                move |subject, key, _type, value| {
                                    if let (0, Some(key)) = (subject, key) {
                                        state.borrow_mut().graph.defaults.apply(key, value);
                                    }
                                    0
                                }
                            })
                            .register();
                        state.borrow_mut().metadata = Some((metadata, listener));
                    }
                    _ => {}
                }
            }
        })
        .register();

    let core_listener = core
        .add_listener_local()
        .done({
            let state = state.clone();
            let core = core.downgrade();
            let mainloop = mainloop.downgrade();
            move |id, seq| {
                if id != pw::core::PW_ID_CORE || state.borrow().pending != Some(seq.seq()) {
                    return;
                }
                let mut s = state.borrow_mut();
                s.phase += 1;
                s.pending = None;
                if s.phase < 2 {
                    if let Some(next) = core.upgrade().and_then(|c| c.sync(0).ok()) {
                        s.pending = Some(next.seq());
                        return;
                    }
                }
                if let Some(l) = mainloop.upgrade() {
                    l.quit();
                }
            }
        })
        .error({
            let mainloop = mainloop.downgrade();
            move |id, _seq, res, message| {
                if id == pw::core::PW_ID_CORE {
                    tracing::warn!("PipeWire error {res}: {message}");
                    if let Some(l) = mainloop.upgrade() {
                        l.quit();
                    }
                }
            }
        })
        .register();

    let timer = mainloop.loop_().add_timer({
        let state = state.clone();
        let mainloop = mainloop.downgrade();
        move |_| {
            state.borrow_mut().timed_out = true;
            if let Some(l) = mainloop.upgrade() {
                l.quit();
            }
        }
    });
    let _ = timer.update_timer(Some(TIMEOUT), None);

    state.borrow_mut().pending = Some(core.sync(0).context("PipeWire roundtrip")?.seq());
    mainloop.run();
    if state.borrow().phase < 2 {
        bail!(if state.borrow().timed_out { "PipeWire did not answer" } else { "PipeWire connection failed" });
    }

    let result = {
        let s = state.borrow();
        act(&s.graph, s.metadata.as_ref().map(|(m, _)| m))
    };
    // Flush writes before disconnecting.
    if result.is_ok() {
        state.borrow_mut().phase = 1;
        state.borrow_mut().pending = Some(core.sync(0).context("PipeWire roundtrip")?.seq());
        let _ = timer.update_timer(Some(TIMEOUT), None);
        mainloop.run();
        let s = state.borrow();
        if s.phase < 2 {
            bail!(if s.timed_out { "PipeWire did not confirm the write" } else { "PipeWire connection failed before the write was confirmed" });
        }
    }
    drop(timer);
    drop(core_listener);
    drop(registry_listener);
    state.borrow_mut().metadata = None;
    result
}

/// The current device landscape.
pub fn current_devices() -> Result<crate::endpoints::DeviceSummary> {
    with_graph(|graph, _| Ok(graph.summary()))
}

/// Makes the node named `id` the configured default of `kind`. An `Audio/Duplex` node can be
/// either, so the direction is never guessed from its class. Our virtual mic may be absent
/// (service off or still starting): the session manager applies the choice once it appears.
pub fn set_default(id: &str, kind: DefaultKind) -> Result<()> {
    with_graph(|graph, metadata| {
        let metadata = metadata.ok_or_else(|| anyhow!("no \"default\" metadata (is WirePlumber running?)"))?;
        let key = default_key(graph, id, kind)?;
        metadata.set_property(0, key, Some("Spa:String:JSON"), Some(&node_name_json(id)));
        Ok(())
    })
}

fn default_key(graph: &Graph, id: &str, kind: DefaultKind) -> Result<&'static str> {
    let node = graph.find(id).map(|(_, n)| n);
    match kind {
        DefaultKind::Playback if node.is_some_and(|n| n.is_sink()) => Ok(CONFIGURED_SINK),
        DefaultKind::Recording if node.is_some_and(|n| n.is_source()) || (node.is_none() && id == MIC_NODE_NAME) => {
            Ok("default.configured.audio.source")
        }
        _ => bail!("no {} device named {id}", kind.label()),
    }
}

/// What [`undo_local_default`] did.
#[derive(Debug, PartialEq, Eq)]
pub enum LocalUndo {
    /// The configured default sink isn't `audiobridge_out`: left alone.
    NotOurs,
    /// No `default` metadata yet (WirePlumber not up): nothing known, worth asking again.
    MetadataUnavailable,
    Restored(String),
    /// No real sink at all: the key was removed instead of naming an absent node.
    Cleared,
}

/// If `default.configured.audio.sink` still names `audiobridge_out` (the engine could not
/// finish, or a crash), points it at a real sink: `remembered` if present, else WirePlumber's
/// real fallback, else any real sink, else removes the key.
pub fn undo_local_default(remembered: Option<&str>) -> Result<LocalUndo> {
    with_graph(|graph, metadata| {
        let Some(metadata) = metadata else { return Ok(LocalUndo::MetadataUnavailable) };
        if graph.defaults.configured_sink.as_deref() != Some(LOCAL_SINK_NAME) {
            return Ok(LocalUndo::NotOurs);
        }
        let real: Vec<&str> = graph.real_sinks().collect();
        match fallback_sink(remembered, graph.defaults.sink.as_deref(), &real) {
            Some(sink) => {
                metadata.set_property(0, CONFIGURED_SINK, Some("Spa:String:JSON"), Some(&node_name_json(sink)));
                Ok(LocalUndo::Restored(sink.to_owned()))
            }
            None => {
                metadata.set_property(0, CONFIGURED_SINK, None, None);
                Ok(LocalUndo::Cleared)
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_written_key_follows_the_requested_direction_not_the_class() {
        let mut g = Graph::default();
        g.add_node(40, Some("alsa_output.speakers"), None, Some("Audio/Sink"));
        g.add_node(41, Some("alsa_input.mic"), None, Some("Audio/Source"));
        g.add_node(42, Some("usb.headset"), None, Some("Audio/Duplex"));
        let key = |id, kind| default_key(&g, id, kind).ok();
        // A duplex device restored as the output never touches the default mic, and vice versa.
        assert_eq!(key("usb.headset", DefaultKind::Playback), Some("default.configured.audio.sink"));
        assert_eq!(key("usb.headset", DefaultKind::Recording), Some("default.configured.audio.source"));
        assert_eq!(key("alsa_output.speakers", DefaultKind::Playback), Some("default.configured.audio.sink"));
        assert_eq!(key("alsa_output.speakers", DefaultKind::Recording), None);
        assert_eq!(key("alsa_input.mic", DefaultKind::Playback), None);
        assert_eq!(key(MIC_NODE_NAME, DefaultKind::Recording), Some("default.configured.audio.source"));
        assert_eq!(key(MIC_NODE_NAME, DefaultKind::Playback), None);
        assert_eq!(key("gone", DefaultKind::Playback), None);
    }
}
