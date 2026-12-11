//! Pure bookkeeping of app playback streams for local mute (no I/O): which `Stream/Output/Audio`
//! nodes are real apps, judged by their *full* node properties (`registry.global.props` lacks
//! e.g. `node.link-group`), and which `target.object` / `target.node` keys of the `default`
//! metadata pin them elsewhere, tracked per key (WirePlumber reads `target.object` first, so
//! removing `target.node` must not hide it). Decides which keys to delete when `local_policy`
//! allows unpinning; `local_out` binds the nodes and writes the metadata.

use std::collections::BTreeMap;

use super::local_out::LOCAL_SINK_NAME;

/// After this many unpin rounds in one activation a stream is left alone: another client keeps
/// pinning it again, and fighting it would flood the metadata.
const MAX_UNPIN_ROUNDS: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKey {
    Object,
    Node,
}

impl TargetKey {
    pub fn parse(key: &str) -> Option<Self> {
        match key {
            "target.object" => Some(Self::Object),
            "target.node" => Some(Self::Node),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Object => "target.object",
            Self::Node => "target.node",
        }
    }
}

/// What a playback stream is, from its full node properties.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamKind {
    /// A real application. `self_target`: a target set in its own node properties, which
    /// metadata removal can't undo.
    App { name: String, self_target: Option<String> },
    /// Never moved: DSP halves (filter-chain/loopback/EasyEffects), streams without an
    /// application, AudioBridge's own.
    Skip(&'static str),
}

/// Classifies a stream by its full `Node.info.props`.
pub fn classify<'a>(get: impl Fn(&str) -> Option<&'a str>) -> StreamKind {
    if get("node.link-group").is_some() {
        return StreamKind::Skip("node.link-group");
    }
    let Some(name) = get("application.name") else {
        return StreamKind::Skip("no application.name");
    };
    if matches!(name, "EasyEffects" | "AudioBridge") {
        return StreamKind::Skip("excluded application");
    }
    let self_target = get("target.object").or_else(|| get("node.target")).filter(|t| *t != "-1");
    StreamKind::App { name: name.to_owned(), self_target: self_target.map(str::to_owned) }
}

#[derive(Debug)]
struct Pin {
    value: String,
    /// Our deletion is in flight; its echo removes the pin.
    deleting: bool,
}

#[derive(Debug, Default)]
struct Targets {
    object: Option<Pin>,
    node: Option<Pin>,
}

impl Targets {
    fn slot(&mut self, key: TargetKey) -> &mut Option<Pin> {
        match key {
            TargetKey::Object => &mut self.object,
            TargetKey::Node => &mut self.node,
        }
    }
}

#[derive(Debug, Default)]
struct Stream {
    /// `None` until the full properties arrived: never unpinned before.
    kind: Option<StreamKind>,
    rounds: u8,
    gave_up: bool,
}

/// One step for the shell.
#[derive(Debug, PartialEq, Eq)]
pub enum Unpin {
    /// Delete `key` of stream `id` (it named `value`).
    Delete { id: u32, app: String, key: TargetKey, value: String },
    /// The stream keeps being pinned again: left alone from now on.
    GiveUp { id: u32, app: String },
}

#[derive(Debug, Default)]
pub struct Streams {
    streams: BTreeMap<u32, Stream>,
    targets: BTreeMap<u32, Targets>,
}

impl Streams {
    /// A `Stream/Output/Audio` global appeared (its full properties are being fetched).
    pub fn added(&mut self, id: u32) {
        self.streams.insert(id, Stream::default());
    }

    pub fn contains(&self, id: u32) -> bool {
        self.streams.contains_key(&id)
    }

    pub fn classified(&mut self, id: u32, kind: StreamKind) {
        if let Some(stream) = self.streams.get_mut(&id) {
            stream.kind = Some(kind);
        }
    }

    /// A global went away: a stream, or any node a target was recorded for.
    pub fn removed(&mut self, id: u32) {
        self.streams.remove(&id);
        self.targets.remove(&id);
    }

    /// A `target.*` event of the `default` metadata (`None` = the key was removed).
    pub fn target(&mut self, id: u32, key: TargetKey, value: Option<&str>) {
        let targets = self.targets.entry(id).or_default();
        *targets.slot(key) = value.map(|v| Pin { value: v.to_owned(), deleting: false });
        if targets.object.is_none() && targets.node.is_none() {
            self.targets.remove(&id);
        }
    }

    /// Every key of subject `id` was cleared at once (`(id, NULL, NULL, NULL)`).
    pub fn clear_subject(&mut self, id: u32) {
        self.targets.remove(&id);
    }

    /// The `default` metadata object was replaced: its targets are unknown until enumerated.
    pub fn clear_targets(&mut self) {
        self.targets.clear();
    }

    /// The mode stopped unpinning: the next activation starts with fresh round counters.
    pub fn rearm(&mut self) {
        for stream in self.streams.values_mut() {
            stream.rounds = 0;
            stream.gave_up = false;
        }
    }

    /// The keys to delete now: set, not "follow the default" (`-1`), not naming our sink
    /// (`ours`, asked per key), not already being deleted, on classified real apps only.
    pub fn unpin(&mut self, ours: impl Fn(TargetKey, &str) -> bool) -> Vec<Unpin> {
        let mut steps = Vec::new();
        for (&id, targets) in &mut self.targets {
            let Some(stream) = self.streams.get_mut(&id) else { continue };
            let Some(StreamKind::App { name, .. }) = &stream.kind else { continue };
            let pinning = |key: TargetKey, pin: &&mut Pin| !pin.deleting && pin.value != "-1" && !ours(key, &pin.value);
            let due: Vec<TargetKey> = [TargetKey::Object, TargetKey::Node]
                .into_iter()
                .filter(|key| targets.slot(*key).as_mut().is_some_and(|pin| pinning(*key, &pin)))
                .collect();
            if due.is_empty() || stream.gave_up {
                continue;
            }
            if stream.rounds >= MAX_UNPIN_ROUNDS {
                stream.gave_up = true;
                steps.push(Unpin::GiveUp { id, app: name.clone() });
                continue;
            }
            stream.rounds += 1;
            for key in due {
                let Some(pin) = targets.slot(key).as_mut() else { continue };
                pin.deleting = true;
                steps.push(Unpin::Delete { id, app: name.clone(), key, value: pin.value.clone() });
            }
        }
        steps
    }
}

/// Whether a `target.*` value names our sink. WirePlumber reads a numeric `target.object` as an
/// `object.serial` and a numeric `target.node` as a global id (`find-defined-target.lua`); the two
/// number spaces overlap, so each key is compared only with its own. `ours`: (global id,
/// `object.serial`) of every `audiobridge_out` global.
pub fn names_ours<'a>(key: TargetKey, value: &str, mut ours: impl Iterator<Item = (u32, Option<&'a str>)>) -> bool {
    value == LOCAL_SINK_NAME
        || ours.any(|(id, serial)| match key {
            TargetKey::Object => serial == Some(value),
            TargetKey::Node => value.parse::<u32>() == Ok(id),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use TargetKey::*;

    const OURS: &str = "audiobridge_out";

    fn ours(_key: TargetKey, v: &str) -> bool {
        v == OURS || v == "77"
    }

    fn app(name: &str) -> StreamKind {
        StreamKind::App { name: name.to_owned(), self_target: None }
    }

    fn delete(id: u32, key: TargetKey, value: &str) -> Unpin {
        Unpin::Delete { id, app: "mpv".to_owned(), key, value: value.to_owned() }
    }

    fn props<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<&'a str> {
        move |k| pairs.iter().find(|(key, _)| *key == k).map(|(_, v)| *v)
    }

    #[test]
    fn a_pinned_stream_opened_later_is_unpinned_then_left_alone_once_deleted() {
        let mut s = Streams::default();
        assert!(s.unpin(ours).is_empty());
        // The player opens after the mode is active; WirePlumber restores its saved target.
        s.added(50);
        s.target(50, Object, Some("31"));
        assert!(s.unpin(ours).is_empty(), "full properties not there yet");
        s.classified(50, app("mpv"));
        assert_eq!(s.unpin(ours), [delete(50, Object, "31")]);
        assert!(s.unpin(ours).is_empty(), "one deletion until its echo");
        s.target(50, Object, None);
        assert!(s.unpin(ours).is_empty());
        // A target arriving late (a mixer move) is handled the same way.
        s.target(50, Object, Some("32"));
        assert_eq!(s.unpin(ours), [delete(50, Object, "32")]);
    }

    #[test]
    fn the_two_target_keys_are_tracked_separately() {
        let mut s = Streams::default();
        s.added(50);
        s.classified(50, app("mpv"));
        s.target(50, Object, Some("31"));
        s.target(50, Node, Some("40"));
        // Removing target.node must not hide the target.object WirePlumber still obeys.
        s.target(50, Node, None);
        assert_eq!(s.unpin(ours), [delete(50, Object, "31")]);
        s.target(50, Node, Some("40"));
        assert_eq!(s.unpin(ours), [delete(50, Node, "40")], "object already being deleted");
    }

    #[test]
    fn follow_the_default_and_targets_naming_our_sink_stay() {
        let mut s = Streams::default();
        for id in [50, 51, 52] {
            s.added(id);
            s.classified(id, app("mpv"));
        }
        s.target(50, Object, Some("-1"));
        s.target(51, Object, Some("77"));
        s.target(52, Node, Some(OURS));
        assert!(s.unpin(ours).is_empty());
    }

    #[test]
    fn dsp_halves_and_non_apps_are_never_unpinned() {
        let dsp = [("application.name", "pipewire"), ("node.link-group", "filter-chain-1"), ("media.class", "Stream/Output/Audio")];
        let app_props = [("application.name", "Firefox"), ("media.class", "Stream/Output/Audio")];
        assert_eq!(classify(props(&dsp)), StreamKind::Skip("node.link-group"));
        assert_eq!(classify(props(&app_props)), app("Firefox"));
        assert_eq!(classify(props(&[("application.name", "EasyEffects")])), StreamKind::Skip("excluded application"));
        assert_eq!(classify(props(&[("media.class", "Stream/Output/Audio")])), StreamKind::Skip("no application.name"));
        let pinned = [("application.name", "pw-play"), ("target.object", "alsa_output.hdmi")];
        assert_eq!(
            classify(props(&pinned)),
            StreamKind::App { name: "pw-play".to_owned(), self_target: Some("alsa_output.hdmi".to_owned()) }
        );
        let mut s = Streams::default();
        s.added(60);
        s.classified(60, classify(props(&dsp)));
        s.target(60, Object, Some("31"));
        assert!(s.unpin(ours).is_empty());
    }

    #[test]
    fn a_client_that_keeps_pinning_is_given_up_once() {
        let mut s = Streams::default();
        s.added(50);
        s.classified(50, app("mpv"));
        for round in 0..MAX_UNPIN_ROUNDS {
            s.target(50, Object, Some("31"));
            assert_eq!(s.unpin(ours), [delete(50, Object, "31")], "round {round}");
        }
        s.target(50, Object, Some("31"));
        assert_eq!(s.unpin(ours), [Unpin::GiveUp { id: 50, app: "mpv".to_owned() }]);
        assert!(s.unpin(ours).is_empty());
        // The next activation tries again.
        s.rearm();
        assert_eq!(s.unpin(ours), [delete(50, Object, "31")]);
    }

    #[test]
    fn removed_nodes_and_a_replaced_metadata_forget_targets() {
        let mut s = Streams::default();
        s.added(50);
        s.classified(50, app("mpv"));
        s.target(50, Object, Some("31"));
        s.clear_targets();
        assert!(s.unpin(ours).is_empty());
        s.target(50, Object, Some("31"));
        s.removed(50);
        s.added(50); // id reused by a new stream
        s.classified(50, app("mpv"));
        assert!(s.unpin(ours).is_empty());
    }

    #[test]
    fn serial_and_global_id_are_compared_per_key() {
        // Speakers (id 47, serial 70); our sink reuses id 70 and has serial 150.
        let ours = |key: TargetKey, v: &str| names_ours(key, v, [(70, Some("150"))].into_iter());
        assert!(!ours(Object, "70"), "the speakers' serial, not our sink");
        assert!(ours(Object, "150"));
        assert!(ours(Node, "70"));
        assert!(!ours(Node, "47"));
        assert!(!ours(Node, "150"), "a serial is not a global id");
        assert!(ours(Object, OURS) && ours(Node, OURS));

        let mut s = Streams::default();
        s.added(50);
        s.classified(50, app("mpv"));
        s.target(50, Object, Some("70"));
        assert_eq!(s.unpin(ours), [delete(50, Object, "70")], "a pinned player must leave the speakers");
        s.target(50, Object, Some("150"));
        s.target(50, Node, Some("70"));
        assert!(s.unpin(ours).is_empty());
    }

    #[test]
    fn a_cleared_subject_forgets_both_keys() {
        let mut s = Streams::default();
        s.added(50);
        s.classified(50, app("mpv"));
        s.target(50, Object, Some("31"));
        s.target(50, Node, Some("40"));
        s.clear_subject(50);
        assert!(s.unpin(ours).is_empty());
    }
}
