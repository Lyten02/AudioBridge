//! What the registry and the `default` metadata tell about the PipeWire graph, and how that maps
//! to the platform-neutral [`DeviceSummary`].

use std::collections::BTreeMap;

use crate::endpoints::{DeviceSummary, EndpointInfo};

use super::local_out::LOCAL_SINK_NAME;
use super::{CAPTURE_NODE_NAME, MIC_NODE_NAME};

/// A node of interest: an audio device (or a virtual device) apps can play to or record from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeEntry {
    pub name: String,
    pub description: String,
    pub class: String,
}

impl NodeEntry {
    pub fn is_sink(&self) -> bool {
        matches!(self.class.as_str(), "Audio/Sink" | "Audio/Duplex")
    }

    pub fn is_source(&self) -> bool {
        matches!(self.class.as_str(), "Audio/Source" | "Audio/Source/Virtual" | "Audio/Duplex")
    }

    fn label(&self) -> String {
        if self.description.is_empty() { self.name.clone() } else { self.description.clone() }
    }
}

/// `default.*` keys of the `default` metadata object (values are node names).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Defaults {
    /// `default.audio.sink`: the sink the session manager actually uses.
    pub sink: Option<String>,
    /// `default.audio.source`: the source the session manager actually uses.
    pub source: Option<String>,
    /// `default.configured.audio.source`: the user's choice (may name an absent node).
    pub configured_source: Option<String>,
    /// `default.configured.audio.sink`: the user's (or the local-mute mode's) choice.
    pub configured_sink: Option<String>,
}

impl Defaults {
    /// Applies one metadata property; returns whether it was one of ours. `value` is `None`
    /// when the key is removed.
    pub fn apply(&mut self, key: &str, value: Option<&str>) -> bool {
        let slot = match key {
            "default.audio.sink" => &mut self.sink,
            "default.audio.source" => &mut self.source,
            "default.configured.audio.source" => &mut self.configured_source,
            "default.configured.audio.sink" => &mut self.configured_sink,
            _ => return false,
        };
        *slot = value.and_then(node_name_from_json);
        true
    }
}

/// Values of the `default` metadata are JSON objects: `{ "name": "alsa_output.pci-…" }`.
pub fn node_name_from_json(value: &str) -> Option<String> {
    let parsed: serde_json::Value = serde_json::from_str(value).ok()?;
    parsed.get("name")?.as_str().filter(|s| !s.is_empty()).map(str::to_owned)
}

/// The JSON value for `default.configured.audio.{sink,source}`.
pub fn node_name_json(name: &str) -> String {
    serde_json::json!({ "name": name }).to_string()
}

#[derive(Clone, Debug)]
struct LinkEntry {
    output: u32,
    input: u32,
    active: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Graph {
    /// Audio device nodes by global id.
    pub nodes: BTreeMap<u32, NodeEntry>,
    pub defaults: Defaults,
    /// Links by global id, including readers (which are not device nodes).
    links: BTreeMap<u32, LinkEntry>,
    /// App names of recording streams by node id.
    recorders: BTreeMap<u32, String>,
    /// Our loopback stream's node (`audiobridge_capture`), once in the registry.
    capture: Option<u32>,
}

impl Graph {
    /// Records a node global if it is an audio device; others are ignored.
    pub fn add_node(&mut self, id: u32, name: Option<&str>, description: Option<&str>, class: Option<&str>) {
        if name == Some(CAPTURE_NODE_NAME) {
            self.capture = Some(id);
        }
        let (Some(name), Some(class)) = (name, class) else { return };
        let entry = NodeEntry { name: name.to_owned(), description: description.unwrap_or_default().to_owned(), class: class.to_owned() };
        if entry.is_sink() || entry.is_source() {
            self.nodes.insert(id, entry);
        }
    }

    pub fn add_recorder(&mut self, id: u32, app: &str) {
        self.recorders.insert(id, app.to_owned());
    }

    pub fn add_link(&mut self, id: u32, output: Option<&str>, input: Option<&str>) {
        if let (Some(output), Some(input)) = (
            output.and_then(|v| v.parse().ok()),
            input.and_then(|v| v.parse().ok()),
        ) {
            self.links.insert(id, LinkEntry { output, input, active: false });
        }
    }

    /// Link info is authoritative for consumption, including passive filter routes.
    pub fn set_link_active(&mut self, id: u32, active: bool) {
        if let Some(link) = self.links.get_mut(&id) {
            link.active = active;
        }
    }

    pub fn remove(&mut self, id: u32) -> bool {
        self.links.remove(&id);
        self.links.retain(|_, link| link.output != id && link.input != id);
        self.recorders.remove(&id);
        if self.capture == Some(id) {
            self.capture = None;
        }
        self.nodes.remove(&id).is_some()
    }

    /// Nodes linked into `input` (its upstream sides), e.g. app streams playing to a sink.
    pub fn link_sources(&self, input: u32) -> impl Iterator<Item = u32> + '_ {
        self.links.values().filter(move |link| link.input == input).map(|link| link.output)
    }

    /// The loopback is linked and every link into it comes from `sink` (its monitor): what it
    /// captures right now is that output's, not a previous default's during a relink.
    pub fn capture_reads_only(&self, sink: u32) -> bool {
        let Some(capture) = self.capture else { return false };
        let mut sources = self.link_sources(capture).peekable();
        sources.peek().is_some() && sources.all(|source| source == sink)
    }

    /// A source adapter can stay Streaming without consumption. A persistent passive
    /// route counts while Active, but not while Paused after its downstream reader closes.
    pub fn mic_demand(&self, streaming: bool) -> bool {
        streaming && self.find_source(MIC_NODE_NAME).is_some_and(|(mic, _)| {
            self.links.values().any(|link| link.output == mic && link.active)
        })
    }

    /// Apps recording the virtual mic right now, each once. A reader behind a filter is not seen.
    pub fn mic_users(&self) -> Vec<String> {
        let Some((mic, _)) = self.find_source(MIC_NODE_NAME) else { return Vec::new() };
        let mut users: Vec<String> = self
            .links
            .values()
            .filter(|link| link.output == mic && link.active)
            .filter_map(|link| self.recorders.get(&link.input).cloned())
            .collect();
        users.sort();
        users.dedup();
        users
    }

    /// The playback node (`Audio/Sink`, `Audio/Duplex`) named `name`. `node.name` is unique only
    /// per direction: a source of the same name is never it.
    pub fn find_sink(&self, name: &str) -> Option<(u32, &NodeEntry)> {
        self.find_where(name, NodeEntry::is_sink)
    }

    /// The recording node (`Audio/Source*`, `Audio/Duplex`) named `name`.
    pub fn find_source(&self, name: &str) -> Option<(u32, &NodeEntry)> {
        self.find_where(name, NodeEntry::is_source)
    }

    fn find_where(&self, name: &str, side: fn(&NodeEntry) -> bool) -> Option<(u32, &NodeEntry)> {
        self.nodes.iter().find(|(_, n)| n.name == name && side(n)).map(|(id, n)| (*id, n))
    }

    /// The sink the session manager uses for playback (what the loopback captures), if present.
    /// While local mute is active this is our own `audiobridge_out`.
    pub fn default_sink(&self) -> Option<(u32, &NodeEntry)> {
        self.find_sink(self.defaults.sink.as_deref()?)
    }

    /// The user's playback devices: every sink except AudioBridge's own nodes.
    fn user_sinks(&self) -> impl Iterator<Item = &NodeEntry> {
        self.nodes.values().filter(|n| n.is_sink() && n.name != MIC_NODE_NAME && n.name != LOCAL_SINK_NAME)
    }

    /// Node names of [`Self::user_sinks`] (local-mute restore candidates).
    pub fn real_sinks(&self) -> impl Iterator<Item = &str> {
        self.user_sinks().map(|n| n.name.as_str())
    }

    pub fn summary(&self) -> DeviceSummary {
        let sources = self.nodes.values().filter(|n| n.is_source());
        let render_endpoints: Vec<_> =
            self.user_sinks().map(|n| EndpointInfo { id: n.name.clone(), name: n.label(), is_cable: false }).collect();
        let capture_endpoints: Vec<_> = sources
            .map(|n| EndpointInfo { id: n.name.clone(), name: n.label(), is_cable: n.name == MIC_NODE_NAME })
            .collect();
        let sink = self.default_sink().map(|(_, n)| n);
        // The user's choice wins: it is what comes back when that device (or our mic) appears.
        let capture_id = self.defaults.configured_source.clone().or_else(|| self.defaults.source.clone());
        let capture_name = capture_id.as_deref().map(|id| {
            self.find_source(id).map_or_else(|| id.to_owned(), |(_, n)| n.label())
        });
        let mic_is_default = [&self.defaults.configured_source, &self.defaults.source]
            .into_iter()
            .any(|n| n.as_deref() == Some(MIC_NODE_NAME));
        // Configured or effective: a crash leaves the configured key pointing at our absent node.
        let render_is_ours = [&self.defaults.configured_sink, &self.defaults.sink]
            .into_iter()
            .any(|n| n.as_deref() == Some(LOCAL_SINK_NAME));
        DeviceSummary {
            default_render_id: sink.map(|n| n.name.clone()),
            default_render_name: sink.map(NodeEntry::label),
            // Our virtual mic is a source; it can never become the playback default.
            default_is_cable: false,
            default_render_is_ours: render_is_ours,
            // The virtual mic is AudioBridge's own node: always available while the service runs,
            // and a default set to it applies as soon as it appears.
            cable_render_id: Some(MIC_NODE_NAME.to_owned()),
            render_endpoints,
            default_capture_id: capture_id,
            default_capture_name: capture_name,
            default_capture_is_cable: mic_is_default,
            cable_capture_id: Some(MIC_NODE_NAME.to_owned()),
            capture_endpoints,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph() -> Graph {
        let mut g = Graph::default();
        g.add_node(40, Some("alsa_output.speakers"), Some("Speakers"), Some("Audio/Sink"));
        g.add_node(41, Some("alsa_input.mic"), Some("Built-in Mic"), Some("Audio/Source"));
        g.add_node(42, Some(MIC_NODE_NAME), Some("AudioBridge"), Some("Audio/Source"));
        g.add_node(43, Some("firefox"), None, Some("Stream/Output/Audio"));
        g.defaults.apply("default.audio.sink", Some(r#"{"name":"alsa_output.speakers"}"#));
        g.defaults.apply("default.audio.source", Some(r#"{"name":"alsa_input.mic"}"#));
        g
    }

    #[test]
    fn streams_are_not_endpoints_and_our_mic_is_marked() {
        let s = graph().summary();
        assert_eq!(s.render_endpoints.len(), 1);
        assert_eq!(s.default_render_id.as_deref(), Some("alsa_output.speakers"));
        assert_eq!(s.default_render_name.as_deref(), Some("Speakers"));
        assert!(!s.default_capture_is_cable);
        let cable: Vec<_> = s.capture_endpoints.iter().filter(|e| e.is_cable).map(|e| e.id.as_str()).collect();
        assert_eq!(cable, [MIC_NODE_NAME]);
        assert_eq!(s.capture_restore_candidate(None).map(|e| e.id.as_str()), Some("alsa_input.mic"));
    }

    #[test]
    fn configured_mic_counts_as_default_even_while_absent() {
        let mut g = graph();
        g.remove(42);
        g.defaults.apply("default.configured.audio.source", Some(&node_name_json(MIC_NODE_NAME)));
        let s = g.summary();
        // WirePlumber fell back to the real mic, but the user's choice is still the virtual mic:
        // turning AudioBridge off must restore the real one as the configured default.
        assert!(s.default_capture_is_cable);
        assert_eq!(s.default_capture_id.as_deref(), Some(MIC_NODE_NAME));
        assert_eq!(s.capture_restore_candidate(Some("alsa_input.mic")).map(|e| e.id.as_str()), Some("alsa_input.mic"));
    }

    #[test]
    fn missing_default_sink_means_no_loopback_source() {
        let mut g = graph();
        g.remove(40);
        assert!(g.summary().default_render_id.is_none());
        g.defaults.apply("default.audio.sink", None);
        assert!(g.default_sink().is_none());
    }

    #[test]
    fn mic_demand_ends_only_when_the_last_reader_link_is_removed() {
        let mut g = graph();
        g.add_link(60, Some("41"), Some("50")); // unrelated microphone
        g.set_link_active(60, true);
        assert!(!g.mic_demand(true));
        g.add_link(61, Some("42"), Some("51"));
        g.set_link_active(61, true);
        g.add_link(62, Some("42"), Some("52"));
        g.set_link_active(62, true);
        assert!(g.mic_demand(true));
        g.remove(61);
        assert!(g.mic_demand(true));
        g.remove(62);
        assert!(!g.mic_demand(true));
        g.add_link(63, Some("42"), Some("53"));
        g.set_link_active(63, true);
        assert!(g.mic_demand(true));
        g.remove(53); // reader node removal can precede its link removal
        assert!(!g.mic_demand(true));
    }

    #[test]
    fn mic_users_are_the_apps_with_an_active_link() {
        let mut g = graph();
        g.add_recorder(51, "Discord");
        g.add_recorder(52, "Firefox");
        // both channels of one app, an idle reader
        for (link, input) in [(61, "51"), (62, "51"), (63, "52")] {
            g.add_link(link, Some("42"), Some(input));
        }
        g.set_link_active(61, true);
        g.set_link_active(62, true);
        assert_eq!(g.mic_users(), ["Discord"]);
        g.remove(51);
        assert!(g.mic_users().is_empty());
    }

    #[test]
    fn removed_mic_and_reused_node_ids_do_not_keep_demand() {
        let mut g = graph();
        g.add_link(60, Some("42"), Some("51"));
        g.set_link_active(60, true);
        assert!(g.mic_demand(true));
        g.remove(42);
        assert!(!g.mic_demand(true));
        g.add_node(42, Some(MIC_NODE_NAME), None, Some("Audio/Source"));
        assert!(!g.mic_demand(true));
        g.add_link(61, Some("42"), Some("51"));
        g.set_link_active(61, true);
        assert!(g.mic_demand(true));
    }
    #[test]
    fn passive_route_requires_active_consumption_even_with_stale_streaming() {
        let mut g = graph();
        g.add_link(60, Some("42"), Some("50")); // persistent passive filter input
        assert!(!g.mic_demand(true)); // unknown/paused route, not a reader
        g.set_link_active(60, true); // downstream recording activates the same route
        assert!(g.mic_demand(true));
        assert!(!g.mic_demand(false)); // link activation can arrive before Streaming
        g.set_link_active(60, false); // last downstream reader closed; route remains
        assert!(!g.mic_demand(true)); // late/stale Streaming cannot reactivate demand
        g.set_link_active(60, true); // a new downstream recording is still supported
        assert!(g.mic_demand(true));
    }

    #[test]
    fn direct_and_passive_routes_handle_both_close_event_orders() {
        for pause_first in [false, true] {
            let mut g = graph();
            g.add_link(60, Some("42"), Some("50")); // idle passive filter
            g.add_link(61, Some("42"), Some("51")); // direct reader
            g.set_link_active(61, true);
            assert!(g.mic_demand(true));
            if pause_first {
                assert!(!g.mic_demand(false));
                g.set_link_active(61, false);
                assert!(!g.mic_demand(true));
            }
            g.remove(51); // node removal may precede link removal/state notification
            g.set_link_active(61, true); // an already queued info must not resurrect it
            assert!(!g.mic_demand(true));
            g.remove(61);
            assert!(!g.mic_demand(true));
        }
    }

    #[test]
    fn our_null_sink_is_never_a_restore_candidate_but_marks_the_default() {
        let mut g = graph();
        g.add_node(44, Some(LOCAL_SINK_NAME), Some("AudioBridge: только телефон"), Some("Audio/Sink"));
        g.add_node(45, Some("alsa_output.hdmi"), Some("Monitor"), Some("Audio/Sink"));
        g.defaults.apply("default.configured.audio.sink", Some(&node_name_json(LOCAL_SINK_NAME)));
        g.defaults.apply("default.audio.sink", Some(&node_name_json(LOCAL_SINK_NAME)));
        let s = g.summary();
        assert!(s.default_render_is_ours);
        // The loopback follows our sink while it is the default...
        assert_eq!(g.default_sink().map(|(id, _)| id), Some(44));
        // ...but it is never offered or remembered as the user's device.
        let ids: Vec<_> = s.render_endpoints.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["alsa_output.speakers", "alsa_output.hdmi"]);
        assert_eq!(g.real_sinks().collect::<Vec<_>>(), ids);
        let restore = s.render_restore_candidate(Some(LOCAL_SINK_NAME)).map(|e| e.id.as_str());
        assert_eq!(restore, Some("alsa_output.speakers"));
    }

    #[test]
    fn a_source_never_stands_for_a_sink_of_the_same_name() {
        let mut g = graph();
        // A source with the lower id, then a sink with the same `node.name`.
        g.add_node(50, Some("X"), Some("X in"), Some("Audio/Source"));
        g.add_node(51, Some("X"), Some("X out"), Some("Audio/Sink"));
        g.defaults.apply("default.audio.sink", Some(&node_name_json("X")));
        g.defaults.apply("default.audio.source", Some(&node_name_json("X")));
        assert_eq!(g.find_sink("X").map(|(id, _)| id), Some(51));
        assert_eq!(g.find_source("X").map(|(id, _)| id), Some(50));
        assert_eq!(g.default_sink().map(|(id, _)| id), Some(51), "the loopback keeps its source");
        assert_eq!(g.summary().default_capture_name.as_deref(), Some("X in"));
        g.remove(51);
        assert_eq!(g.find_sink("X"), None, "the source is no playback target");
        assert_eq!(g.default_sink(), None);
        // A duplex node is both.
        g.add_node(52, Some("D"), None, Some("Audio/Duplex"));
        assert_eq!(g.find_sink("D").map(|(id, _)| id), Some(52));
        assert_eq!(g.find_source("D").map(|(id, _)| id), Some(52));
    }

    #[test]
    fn configured_sink_left_by_a_crash_still_counts_as_ours() {
        let mut g = graph();
        // kill -9: our node is gone, WirePlumber fell back, the configured key still names it.
        g.defaults.apply("default.configured.audio.sink", Some(&node_name_json(LOCAL_SINK_NAME)));
        assert_eq!(g.defaults.configured_sink.as_deref(), Some(LOCAL_SINK_NAME));
        assert!(g.summary().default_render_is_ours);
        g.defaults.apply("default.configured.audio.sink", Some(&node_name_json("alsa_output.speakers")));
        assert!(!g.summary().default_render_is_ours);
        g.defaults.apply("default.configured.audio.sink", None);
        assert_eq!(g.defaults.configured_sink, None);
    }

    #[test]
    fn capture_reads_only_the_watched_output_after_a_relink() {
        let mut g = Graph::default();
        g.add_node(41, Some("pc_speakers"), None, Some("Audio/Sink"));
        g.add_node(42, Some("pc_hdmi"), None, Some("Audio/Sink"));
        assert!(!g.capture_reads_only(41), "no loopback yet");
        g.add_node(70, Some(CAPTURE_NODE_NAME), None, Some("Stream/Input/Audio"));
        assert!(!g.capture_reads_only(41), "not linked yet");
        g.add_link(80, Some("41"), Some("70"));
        g.add_link(81, Some("41"), Some("70"));
        assert!(g.capture_reads_only(41));
        assert!(!g.capture_reads_only(42), "default moved, links not yet");
        g.add_link(82, Some("42"), Some("70")); // the new link appears before the old ones go
        assert!(!g.capture_reads_only(42) && !g.capture_reads_only(41), "both monitors feed it");
        g.remove(80);
        g.remove(81);
        assert!(g.capture_reads_only(42));
        g.remove(70);
        assert!(!g.capture_reads_only(42), "loopback gone");
    }
}
