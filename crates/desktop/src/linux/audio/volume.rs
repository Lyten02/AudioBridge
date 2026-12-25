//! Volume of the PC output (the default sink; while local mute holds, our `audiobridge_out`)
//! and the gain it puts on the phone's stream ([`capture_gain`]). Reading: the node's `Props` param (PipeWire pushes every change,
//! from us, the desktop's mixer or media keys). Writing: `wpctl`, which goes through
//! WirePlumber's mixer API and so updates hardware routes the same way every desktop mixer does.

use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;

use audiobridge_core::proto::MAX_LEVEL;
use audiobridge_core::session::Volume;
use pipewire::spa::pod::deserialize::PodDeserializer;
use pipewire::spa::pod::{Pod, Value, ValueArray};
use pipewire::spa::sys::{SPA_PROP_channelVolumes, SPA_PROP_mute, SPA_PROP_params};

/// The audioconvert parameter that makes a sink's monitor carry its volume and mute.
const MONITOR_CHANNEL_VOLUMES: &str = "monitor.channel-volumes";

/// Volume, mute and the monitor mode from a `Props` param. `None` if it carries none of them
/// (partial updates).
pub fn parse_props(pod: &Pod) -> Option<PropsUpdate> {
    let (_, value) = PodDeserializer::deserialize_any_from(pod.as_bytes()).ok()?;
    let Value::Object(object) = value else { return None };
    let mut update = PropsUpdate::default();
    for prop in object.properties {
        match (prop.key, prop.value) {
            (key, Value::ValueArray(ValueArray::Float(v))) if key == SPA_PROP_channelVolumes && !v.is_empty() => {
                let linear = v.iter().copied().fold(0.0, f32::max);
                update.linear = Some(linear);
                update.level = Some(level_from_linear(linear));
            }
            (key, Value::Bool(m)) if key == SPA_PROP_mute => update.muted = Some(m),
            // `params` is a struct of key/value pairs: [String key, value, String key, value, ...].
            (key, Value::Struct(fields)) if key == SPA_PROP_params => {
                update.monitor_volumes = fields.as_chunks::<2>().0.iter().find_map(|pair| match pair {
                    [Value::String(k), Value::Bool(v)] if k == MONITOR_CHANNEL_VOLUMES => Some(*v),
                    _ => None,
                });
            }
            _ => {}
        }
    }
    (update.level.is_some() || update.muted.is_some() || update.monitor_volumes.is_some()).then_some(update)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PropsUpdate {
    pub level: Option<u8>,
    /// Exact linear channel volume (max over channels), before rounding into `level`.
    pub linear: Option<f32>,
    pub muted: Option<bool>,
    /// `monitor.channel-volumes`: the sink's monitor (what the loopback captures) follows its
    /// volume and mute. PipeWire's default for hardware outputs is `false`.
    pub monitor_volumes: Option<bool>,
}

/// What is known so far about the watched sink's `Props`; every field is kept on its own, so a
/// `mute` that arrives before the first `channelVolumes` is not lost.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SinkProps {
    pub level: Option<u8>,
    pub linear: Option<f32>,
    pub muted: Option<bool>,
    pub monitor_volumes: Option<bool>,
}

impl SinkProps {
    pub fn merge(&mut self, update: PropsUpdate) {
        self.level = update.level.or(self.level);
        self.linear = update.linear.or(self.linear);
        self.muted = update.muted.or(self.muted);
        self.monitor_volumes = update.monitor_volumes.or(self.monitor_volumes);
    }

    /// A complete volume needs a level; mute unknown so far counts as unmuted.
    pub fn volume(&self) -> Option<Volume> {
        self.level.map(|level| Volume { level, muted: self.muted.unwrap_or(false) })
    }

    pub fn gain(&self, is_local_out: bool) -> f32 {
        capture_gain(self.linear, self.muted == Some(true), self.monitor_volumes, is_local_out)
    }
}

/// Gain the loopback applies to the default sink's monitor so the phone hears app × PC volume.
/// A post-fader monitor (`monitor.channel-volumes=true`, always our `audiobridge_out`) already
/// carries the sink's volume and mute: unity, never twice. A pre-fader one (hardware outputs'
/// default) carries neither: the sink's linear volume, silence when muted. Until the level is
/// known (a new default, before its first `Props`) or when it is not a number: silence, never a
/// unity burst from a quiet or muted output.
pub fn capture_gain(linear: Option<f32>, muted: bool, monitor_volumes: Option<bool>, is_local_out: bool) -> f32 {
    if is_local_out || monitor_volumes == Some(true) {
        1.0
    } else if muted {
        0.0
    } else {
        linear.filter(|v| v.is_finite()).map_or(0.0, |v| v.clamp(0.0, 1.0))
    }
}

/// Channel volumes are linear amplitude; mixers (wpctl, pavucontrol, the phone's slider) show the
/// cubic scale: percent = cbrt(linear) × 100.
pub fn level_from_linear(linear: f32) -> u8 {
    (linear.max(0.0).cbrt() * 100.0).round().min(f32::from(MAX_LEVEL)) as u8
}

/// One `wpctl` call; `generation` is the [`VolumeWriter`] target it was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Level { generation: u64, node: u32, level: u8 },
    Mute { generation: u64, node: u32, muted: bool },
}

/// Runs `wpctl` off the PipeWire thread; a dragged slider's burst collapses to the latest value.
///
/// `wpctl` (WirePlumber 0.5) addresses nodes only by their global id, which PipeWire reuses once
/// a node is gone. Every request carries the writer's generation; [`Self::invalidate`] (the
/// watched output was removed or replaced, the connection dropped) makes every request still
/// queued stale, and the thread checks it right before it starts each `wpctl`. What remains is
/// one already running `wpctl` racing the node's removal: then it fails or, if the server reused
/// the id within those milliseconds, reaches the new node once.
pub struct VolumeWriter {
    tx: Option<Sender<Op>>,
    generation: Arc<AtomicU64>,
    join: Option<JoinHandle<()>>,
}

impl VolumeWriter {
    pub fn spawn() -> Self {
        let (tx, rx) = mpsc::channel();
        let generation = Arc::new(AtomicU64::new(0));
        let current = generation.clone();
        let spawned = std::thread::Builder::new()
            .name("volume-writer".into())
            .spawn(move || write_loop(&rx, &current, wpctl));
        match spawned {
            Ok(join) => Self { tx: Some(tx), generation, join: Some(join) },
            Err(e) => {
                tracing::warn!("volume writer thread: {e}; PC volume control disabled");
                Self { tx: None, generation, join: None }
            }
        }
    }

    pub fn set_level(&self, node: u32, level: u8) {
        self.send(Op::Level { generation: self.current(), node, level: level.min(MAX_LEVEL) });
    }

    pub fn set_mute(&self, node: u32, muted: bool) {
        self.send(Op::Mute { generation: self.current(), node, muted });
    }

    /// The target node changed or went away: requests not yet started are dropped.
    pub fn invalidate(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    fn current(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    fn send(&self, op: Op) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(op);
        }
    }
}

impl Drop for VolumeWriter {
    fn drop(&mut self) {
        self.invalidate();
        drop(self.tx.take());
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn write_loop(rx: &Receiver<Op>, generation: &AtomicU64, mut run: impl FnMut(&[&str])) {
    while let Ok(first) = rx.recv() {
        let mut level = None;
        let mut mute = None;
        for op in std::iter::once(first).chain(rx.try_iter()) {
            match op {
                Op::Level { .. } => level = Some(op),
                Op::Mute { .. } => mute = Some(op),
            }
        }
        for op in [level, mute].into_iter().flatten() {
            let (op_generation, node, command, value) = match op {
                Op::Level { generation, node, level } => {
                    (generation, node, "set-volume", format!("{:.2}", f32::from(level) / 100.0))
                }
                Op::Mute { generation, node, muted } => (generation, node, "set-mute", u8::from(muted).to_string()),
            };
            if op_generation != generation.load(Ordering::SeqCst) {
                tracing::debug!(node, "volume request dropped: its output was removed or replaced");
                continue;
            }
            run(&[command, &node.to_string(), &value]);
        }
    }
}

fn wpctl(args: &[&str]) {
    match Command::new("wpctl").args(args).output() {
        Ok(out) if out.status.success() => tracing::debug!("wpctl {}", args.join(" ")),
        Ok(out) => tracing::warn!(
            "wpctl {} failed ({}): {}",
            args.join(" "),
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ),
        Err(e) => tracing::warn!("cannot run wpctl (WirePlumber): {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_volume_maps_to_mixer_percent() {
        assert_eq!(level_from_linear(1.0), 100);
        assert_eq!(level_from_linear(0.125), 50);
        assert_eq!(level_from_linear(0.0), 0);
        // software boost above 100 % is reported as the maximum the protocol carries
        assert_eq!(level_from_linear(3.0), MAX_LEVEL);
    }

    #[test]
    fn partial_props_updates_keep_the_other_half() {
        let mut known = SinkProps { level: Some(40), linear: Some(0.064), muted: Some(false), monitor_volumes: Some(false) };
        known.merge(PropsUpdate { muted: Some(true), ..PropsUpdate::default() });
        assert_eq!(known.volume(), Some(Volume { level: 40, muted: true }));
        known.merge(PropsUpdate { level: Some(70), linear: Some(0.343), ..PropsUpdate::default() });
        assert_eq!(known.volume(), Some(Volume { level: 70, muted: true }));
        assert_eq!(known.linear, Some(0.343));
    }

    #[test]
    fn mute_before_the_first_level_is_kept() {
        let mut props = SinkProps::default();
        props.merge(PropsUpdate { muted: Some(true), ..PropsUpdate::default() });
        assert_eq!(props.volume(), None);
        assert_eq!(props.gain(false), 0.0);
        props.merge(PropsUpdate { level: Some(80), linear: Some(0.512), ..PropsUpdate::default() });
        assert_eq!(props.volume(), Some(Volume { level: 80, muted: true }));
        assert_eq!(props.gain(false), 0.0, "still muted: silence, not 0.512");
    }

    #[test]
    fn pre_fader_outputs_scale_the_phone_stream_post_fader_ones_never_twice() {
        let pre = |linear, muted| capture_gain(linear, muted, Some(false), false);
        assert_eq!(pre(Some(1.0), false), 1.0);
        assert_eq!(pre(Some(0.125), false), 0.125, "50 % on the mixer's cubic scale");
        assert_eq!(pre(Some(0.0), false), 0.0);
        assert_eq!(pre(Some(0.512), true), 0.0, "muted: silence");
        assert_eq!(pre(Some(f32::NAN), false), 0.0);
        assert_eq!(pre(Some(2.0), false), 1.0, "software boost is not passed on");
        assert_eq!(pre(None, false), 0.0, "unknown yet: silence, not a unity burst");
        assert_eq!(capture_gain(None, false, None, false), 0.0, "new default before its Props");
        assert_eq!(capture_gain(None, false, Some(true), false), 1.0);
        assert_eq!(capture_gain(None, false, None, true), 1.0);
        assert_eq!(capture_gain(Some(0.125), false, None, false), 0.125, "monitor mode unknown: pre-fader default");
        // The monitor already carries volume and mute.
        assert_eq!(capture_gain(Some(0.125), true, Some(true), false), 1.0);
        assert_eq!(capture_gain(Some(0.125), true, None, true), 1.0, "audiobridge_out, before its Props");
    }

    fn run_queued(ops: &[Op], generation: u64) -> Vec<String> {
        let (tx, rx) = mpsc::channel();
        for op in ops {
            tx.send(*op).unwrap();
        }
        drop(tx);
        let mut ran = Vec::new();
        write_loop(&rx, &AtomicU64::new(generation), |args| ran.push(args.join(" ")));
        ran
    }

    #[test]
    fn requests_queued_for_a_removed_or_replaced_output_never_run() {
        // Queued for node 41 (generation 0); node 41 was removed, the id reused by a mic, and
        // the writer invalidated before the thread got to them.
        let stale = [
            Op::Level { generation: 0, node: 41, level: 70 },
            Op::Mute { generation: 0, node: 41, muted: true },
        ];
        assert!(run_queued(&stale, 1).is_empty());
        // A request for the new target (generation 1) after the stale ones still runs.
        let mut ops = stale.to_vec();
        ops.push(Op::Level { generation: 1, node: 45, level: 30 });
        assert_eq!(run_queued(&ops, 1), ["set-volume 45 0.30"]);
        // Nothing invalidated: the burst collapses to the latest level and mute.
        let ops = [
            Op::Level { generation: 2, node: 41, level: 10 },
            Op::Mute { generation: 2, node: 41, muted: true },
            Op::Level { generation: 2, node: 41, level: 81 },
        ];
        assert_eq!(run_queued(&ops, 2), ["set-volume 41 0.81", "set-mute 41 1"]);
    }
}
