//! Tests of `local_policy`. `World` simulates PipeWire/WirePlumber asynchronously: metadata
//! writes stay in flight until `echo`, the effective default and the app links move only on
//! `rescan`, and our node appears in the registry only on `announce`.

use std::collections::VecDeque;

use super::*;
use Action::*;

const SPEAKERS: &str = "alsa_output.speakers";
const HDMI: &str = "alsa_output.hdmi";
const USB: &str = "alsa_output.usb-headset";
const OUT: &str = LOCAL_SINK_NAME;

const ON: Inputs = Inputs { local_mute: true, service_enabled: true, pc_audio: true, connected: true };

fn with(f: impl FnOnce(&mut Inputs)) -> Inputs {
    let mut i = ON;
    f(&mut i);
    i
}

fn write(sink: &str) -> Action {
    WriteDefault { sink: Some(sink.to_owned()), attempt: 0 }
}

const RELEASED: Action = DestroySink(DestroyReason::Released);

struct World {
    policy: LocalPolicy,
    graph: GraphStatus,
    configured: Option<String>,
    effective: Option<String>,
    real: Vec<&'static str>,
    held: bool,
    present: bool,
    failed: bool,
    /// App streams are linked into our sink.
    in_use: bool,
    /// Metadata writes not echoed yet, in order.
    inflight: VecDeque<Option<String>>,
    t0: Instant,
    log: Vec<Action>,
}

impl World {
    /// A graph with speakers and HDMI where `configured` is the configured default.
    fn new(configured: Option<&str>) -> Self {
        let t0 = Instant::now();
        let mut w = Self {
            policy: LocalPolicy::default(),
            graph: GraphStatus::Ready(t0),
            configured: None,
            effective: None,
            real: vec![HDMI, SPEAKERS],
            held: false,
            present: false,
            failed: false,
            in_use: false,
            inflight: VecDeque::new(),
            t0,
            log: Vec::new(),
        };
        w.set_external(configured);
        w.rescan();
        w
    }

    fn at(&self, ms: u64) -> Instant {
        self.t0 + Duration::from_millis(ms)
    }

    /// Someone else (the user, a panel, WirePlumber's state) writes the configured default.
    fn set_external(&mut self, sink: Option<&str>) {
        self.configured = sink.map(str::to_owned);
        self.policy.configured_event(sink);
    }

    fn plan_at(&mut self, inputs: Inputs, ms: u64) -> Plan {
        let real = self.real.clone();
        let obs = Observed {
            graph: self.graph,
            configured: self.configured.as_deref(),
            effective: self.effective.as_deref(),
            sink_held: self.held,
            sink_present: self.present,
            sink_failed: self.failed,
            sink_in_use: self.in_use,
            real_sinks: &real,
        };
        let plan = self.policy.plan(inputs, &obs, self.at(ms));
        for a in &plan.actions {
            match a {
                CreateSink => self.held = true,
                WriteDefault { sink, .. } => self.inflight.push_back(sink.clone()),
                DestroySink(_) => {
                    self.held = false;
                    self.present = false;
                    self.in_use = false;
                }
                Resync => {}
            }
        }
        self.log.extend(plan.actions.iter().cloned());
        plan
    }

    fn announce(&mut self) {
        self.present = self.held;
    }

    /// Delivers the oldest metadata write's echo.
    fn echo(&mut self) {
        let sink = self.inflight.pop_front().expect("a write in flight");
        self.configured = sink.clone();
        self.policy.configured_event(sink.as_deref());
    }

    /// WirePlumber recomputes the effective default and relinks the apps that follow it.
    fn rescan(&mut self) {
        let configured = self.configured.as_deref();
        let usable = |name: &str| self.real.contains(&name) || (name == OUT && self.present);
        self.effective = configured
            .filter(|c| usable(c))
            .or(self.real.first().copied())
            .map(str::to_owned);
        self.in_use = self.effective.as_deref() == Some(OUT);
    }

    /// Lets the graph catch up and plans again, until nothing changes (same instant).
    fn settle(&mut self, inputs: Inputs, ms: u64) -> Plan {
        loop {
            self.announce();
            while !self.inflight.is_empty() {
                self.echo();
            }
            self.rescan();
            let plan = self.plan_at(inputs, ms);
            if plan.actions.is_empty() && self.inflight.is_empty() && self.present == self.held {
                return plan;
            }
        }
    }

    fn take_log(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.log)
    }

    fn observed(&self) -> Observed<'_> {
        Observed {
            graph: self.graph,
            configured: self.configured.as_deref(),
            effective: self.effective.as_deref(),
            sink_held: self.held,
            sink_present: self.present,
            sink_failed: self.failed,
            sink_in_use: self.in_use,
            real_sinks: &[],
        }
    }
}

fn active_world() -> World {
    let mut w = World::new(Some(SPEAKERS));
    assert_eq!(w.settle(ON, 0).state, LocalMuteState::Active);
    assert_eq!(w.take_log(), [CreateSink, write(OUT)]);
    assert_eq!(w.effective.as_deref(), Some(OUT));
    assert!(w.in_use);
    w
}

#[test]
fn switches_on_in_order_and_reports_active_only_once_confirmed() {
    let mut w = World::new(Some(SPEAKERS));
    let plan = w.plan_at(ON, 0);
    assert_eq!((plan.actions.as_slice(), plan.state), ([CreateSink].as_slice(), LocalMuteState::Engaging));
    assert!(w.plan_at(ON, 5).actions.is_empty(), "not in the registry yet");
    w.announce();
    let plan = w.plan_at(ON, 10);
    assert_eq!(plan.actions, [write(OUT)]);
    assert_eq!(plan.state, LocalMuteState::Engaging);
    assert!(w.plan_at(ON, 15).actions.is_empty(), "one write until it is echoed");
    w.echo();
    let plan = w.plan_at(ON, 20);
    assert_eq!(plan.state, LocalMuteState::Engaging, "configured is ours, effective still the speakers");
    assert!(!plan.unpin);
    w.rescan();
    let plan = w.plan_at(ON, 25);
    assert_eq!(plan.state, LocalMuteState::Active);
    assert!(plan.unpin);
}

#[test]
fn unpinning_stays_allowed_for_the_whole_activation() {
    let mut w = active_world();
    // Every later step (a stream opened later, a target arriving late) may unpin again.
    for ms in [100, 5_000, 60_000] {
        assert!(w.plan_at(ON, ms).unpin, "at {ms} ms");
    }
    let gone = with(|i| i.connected = false);
    let plan = w.plan_at(gone, 61_000);
    assert_eq!(plan.state, LocalMuteState::Grace);
    assert!(plan.unpin, "the speakers stay silent during the grace too");
    assert!(!w.plan_at(with(|i| i.local_mute = false), 61_100).unpin);
}

#[test]
fn off_destroys_only_after_the_effective_default_and_links_left() {
    let mut w = active_world();
    let off = with(|i| i.local_mute = false);
    let plan = w.plan_at(off, 10);
    assert_eq!(plan.actions, [write(SPEAKERS)]);
    assert_eq!(plan.state, LocalMuteState::Off);
    w.echo(); // configured = speakers, but WirePlumber has not relinked yet
    assert_eq!(w.effective.as_deref(), Some(OUT));
    assert!(w.plan_at(off, 20).actions.is_empty(), "effective and links still on our sink");
    w.effective = Some(SPEAKERS.to_owned()); // effective moves first, the links lag
    assert!(w.plan_at(off, 30).actions.is_empty(), "an app is still linked to our sink");
    w.in_use = false;
    assert_eq!(w.plan_at(off, 40).actions, [RELEASED]);
}

#[test]
fn release_gives_up_after_the_timeout_and_then_counts_as_settled() {
    let mut w = active_world();
    let stop = with(|i| i.service_enabled = false);
    assert_eq!(w.plan_at(stop, 0).actions, [write(SPEAKERS)]);
    w.echo(); // WirePlumber never moves the effective default off our sink
    assert!(w.plan_at(stop, 1_499).actions.is_empty());
    assert!(!w.policy.settled(&w.observed(), w.at(1_499)));
    assert_eq!(w.plan_at(stop, 1_500).actions, [DestroySink(DestroyReason::Timeout)]);
    assert!(w.policy.settled(&w.observed(), w.at(1_500)));
}

#[test]
fn unechoed_writes_are_resent_with_a_backoff() {
    // A takeover whose echo never comes (e.g. WirePlumber restarting) is sent again.
    let mut w = World::new(Some(SPEAKERS));
    w.plan_at(ON, 0);
    w.announce();
    assert_eq!(w.plan_at(ON, 0).actions, [write(OUT)]);
    w.inflight.clear(); // lost
    assert!(w.plan_at(ON, 999).actions.is_empty());
    let resend = |attempt| WriteDefault { sink: Some(OUT.to_owned()), attempt };
    let plan = w.plan_at(ON, 1_000);
    assert_eq!(plan.actions, [resend(1)]);
    assert_eq!(plan.wake_at, Some(w.at(3_000)));
    assert!(w.plan_at(ON, 2_999).actions.is_empty());
    assert_eq!(w.plan_at(ON, 3_000).actions, [Resync], "the resend went unechoed too: re-read");
    w.inflight.truncate(1);
    w.echo();
    w.rescan();
    assert_eq!(w.plan_at(ON, 3_010).state, LocalMuteState::Active);
}

#[test]
fn quick_off_then_on_before_the_restore_echo_is_not_a_manual_switch() {
    let mut w = active_world();
    let off = with(|i| i.local_mute = false);
    assert_eq!(w.plan_at(off, 10).actions, [write(SPEAKERS)]);
    // On again before WirePlumber echoed the restore: the sink is still there.
    let plan = w.plan_at(ON, 20);
    assert_eq!(plan.actions, [write(OUT)], "the takeover is queued behind the restore");
    w.echo(); // our late restore echo: speakers
    let plan = w.plan_at(ON, 30);
    assert_ne!(plan.state, LocalMuteState::Manual);
    assert!(plan.actions.is_empty(), "no destroy, no second takeover");
    w.echo();
    w.rescan();
    let plan = w.settle(ON, 40);
    assert_eq!(plan.state, LocalMuteState::Active);
    assert_eq!(w.take_log(), [write(SPEAKERS), write(OUT)]);
}

#[test]
fn reconnect_after_the_grace_with_a_late_restore_echo_is_not_manual() {
    let mut w = active_world();
    let gone = with(|i| i.connected = false);
    assert!(w.plan_at(gone, 1_000).actions.is_empty());
    assert_eq!(w.plan_at(gone, 4_000).actions, [write(SPEAKERS)]);
    // The phone is back before the restore echo arrives.
    assert_eq!(w.plan_at(ON, 4_100).actions, [write(OUT)]);
    w.echo();
    assert_eq!(w.settle(ON, 4_200).state, LocalMuteState::Active);
}

#[test]
fn off_right_after_on_waits_for_the_takeover_echo_and_restores() {
    let mut w = World::new(Some(SPEAKERS));
    w.plan_at(ON, 0);
    w.announce();
    assert_eq!(w.plan_at(ON, 10).actions, [write(OUT)]);
    let off = with(|i| i.local_mute = false);
    // configured still reads "speakers" (stale): no destroy while our takeover is in flight.
    let plan = w.plan_at(off, 20);
    assert_eq!(plan.actions, [write(SPEAKERS)], "restore queued behind the takeover");
    w.echo(); // takeover lands
    w.rescan();
    assert!(w.plan_at(off, 30).actions.is_empty(), "the restore is still in flight");
    w.echo(); // restore lands
    assert!(w.plan_at(off, 40).actions.is_empty(), "apps are still on our sink");
    w.rescan();
    assert_eq!(w.plan_at(off, 50).actions, [RELEASED]);
    assert_eq!(w.configured.as_deref(), Some(SPEAKERS));
}

#[test]
fn restores_the_live_output_seen_before_the_takeover() {
    // No configured default: WirePlumber picked the speakers, then a USB headset by priority.
    let mut w = World::new(None);
    w.policy.remember(Some(SPEAKERS.to_owned())); // the settings still name the old speakers
    w.real.insert(0, USB);
    w.rescan();
    assert_eq!(w.effective.as_deref(), Some(USB));
    w.settle(ON, 0);
    w.settle(with(|i| i.local_mute = false), 100);
    assert_eq!(w.configured.as_deref(), Some(USB));
    assert_eq!(w.take_log(), [CreateSink, write(OUT), write(USB), RELEASED]);
}

#[test]
fn phone_drop_keeps_the_speakers_silent_for_the_grace_then_restores() {
    let mut w = active_world();
    let gone = with(|i| i.connected = false);
    let plan = w.plan_at(gone, 1_000);
    assert!(plan.actions.is_empty());
    assert_eq!(plan.state, LocalMuteState::Grace);
    assert_eq!(plan.wake_at, Some(w.at(4_000)));
    assert!(w.plan_at(gone, 3_999).actions.is_empty());
    assert_eq!(w.settle(gone, 4_000).state, LocalMuteState::Waiting);
    assert_eq!(w.take_log(), [write(SPEAKERS), RELEASED]);
    // The phone comes back later: the mode resumes.
    assert_eq!(w.settle(ON, 10_000).state, LocalMuteState::Active);
    assert_eq!(w.take_log(), [CreateSink, write(OUT)]);
}

#[test]
fn phone_back_within_the_grace_touches_nothing() {
    let mut w = active_world();
    w.settle(with(|i| i.connected = false), 1_000);
    let plan = w.settle(ON, 2_000);
    assert_eq!(plan.state, LocalMuteState::Active);
    assert_eq!(plan.wake_at, None);
    assert!(w.take_log().is_empty(), "no restore, no destroy, no re-create");
    assert!(w.plan_at(ON, 4_500).actions.is_empty(), "the old grace deadline releases nothing");
}

#[test]
fn pc_audio_local_mute_or_service_off_release_at_once() {
    for off in [with(|i| i.pc_audio = false), with(|i| i.local_mute = false), with(|i| i.service_enabled = false)] {
        let mut w = active_world();
        let plan = w.plan_at(off, 10);
        assert_eq!(plan.actions, [write(SPEAKERS)], "{off:?}");
        assert_eq!(plan.wake_at, Some(w.at(10) + WRITE_RETRY), "{off:?}");
        w.settle(off, 20);
        assert_eq!(w.take_log(), [write(SPEAKERS), RELEASED], "{off:?}");
        assert!(!w.held);
    }
}

#[test]
fn manual_switch_is_respected_and_destroys_only_after_relinking() {
    let mut w = active_world();
    w.set_external(Some(HDMI)); // Quickshell: the user picked the monitor's speakers
    let plan = w.plan_at(ON, 100);
    assert_eq!(plan.state, LocalMuteState::Manual);
    assert!(plan.actions.is_empty(), "effective and links still on our sink: no destroy yet");
    w.rescan();
    assert_eq!(w.plan_at(ON, 110).actions, [RELEASED], "no restore over the user's choice");
    assert_eq!(w.configured.as_deref(), Some(HDMI));
    assert!(w.settle(ON, 5_000).actions.is_empty());
    // A short phone blip is the same connection.
    w.settle(with(|i| i.connected = false), 6_000);
    assert_eq!(w.settle(ON, 7_000).state, LocalMuteState::Manual);
    w.take_log();
    // The user's pick is the new restore target.
    w.settle(with(|i| i.local_mute = false), 8_000);
    w.settle(ON, 8_100);
    w.settle(with(|i| i.local_mute = false), 8_200);
    assert_eq!(w.configured.as_deref(), Some(HDMI));
}

#[test]
fn manual_override_resets_on_toggles_and_on_a_new_connection() {
    let resets: [&dyn Fn(&mut World) -> u64; 3] = [
        &|w| {
            w.settle(with(|i| i.local_mute = false), 200);
            200
        },
        &|w| {
            w.settle(with(|i| i.pc_audio = false), 200);
            200
        },
        &|w| {
            w.settle(with(|i| i.connected = false), 200);
            w.settle(with(|i| i.connected = false), 5_000);
            5_000
        },
    ];
    for (n, reset) in resets.iter().enumerate() {
        let mut w = active_world();
        w.set_external(Some(HDMI));
        assert_eq!(w.settle(ON, 100).state, LocalMuteState::Manual, "case {n}");
        let at = reset(&mut w);
        w.take_log();
        assert_eq!(w.settle(ON, at + 100).state, LocalMuteState::Active, "case {n}");
        assert_eq!(w.take_log(), [CreateSink, write(OUT)], "case {n}");
    }
}

#[test]
fn crash_leftover_default_is_restored_at_start_when_inactive() {
    for inputs in [with(|i| i.local_mute = false), with(|i| i.connected = false)] {
        let mut w = World::new(Some(OUT)); // a SIGKILL left configured = ours
        w.policy.remember(Some(SPEAKERS.to_owned()));
        assert_ne!(w.settle(inputs, 0).state, LocalMuteState::Active);
        assert_eq!(w.take_log(), [write(SPEAKERS)], "{inputs:?}");
        assert_eq!(w.configured.as_deref(), Some(SPEAKERS));
    }
}

#[test]
fn crash_leftover_is_adopted_when_the_mode_is_wanted() {
    let mut w = World::new(Some(OUT));
    assert_eq!(w.settle(ON, 0).state, LocalMuteState::Active);
    assert_eq!(w.take_log(), [CreateSink], "already the default: no second write");
}

#[test]
fn a_remembered_sink_still_being_announced_is_awaited_before_a_fallback() {
    let mut w = World::new(Some(OUT));
    w.policy.remember(Some(SPEAKERS.to_owned()));
    w.real = vec![HDMI]; // PipeWire restarted: the speakers' node comes a moment later
    let off = with(|i| i.local_mute = false);
    let plan = w.plan_at(off, 0);
    assert!(plan.actions.is_empty());
    assert_eq!(plan.wake_at, Some(w.at(0) + FALLBACK_SETTLE));
    w.real.push(SPEAKERS);
    assert_eq!(w.plan_at(off, 500).actions, [write(SPEAKERS)]);
    // Still missing after the settle time: WirePlumber's real fallback.
    let mut w = World::new(Some(OUT));
    w.policy.remember(Some("alsa_output.usb_gone".to_owned()));
    assert!(w.plan_at(off, 0).actions.is_empty());
    assert_eq!(w.plan_at(off, 2_000).actions, [write(HDMI)]);
    // During shutdown there is no time to wait.
    let mut w = World::new(Some(OUT));
    w.policy.remember(Some("alsa_output.usb_gone".to_owned()));
    assert_eq!(w.plan_at(with(|i| i.service_enabled = false), 0).actions, [write(HDMI)]);
}

#[test]
fn restore_fallbacks_never_name_our_sink() {
    let real = [HDMI, SPEAKERS];
    assert_eq!(fallback_sink(Some("gone"), Some(SPEAKERS), &real), Some(SPEAKERS));
    assert_eq!(fallback_sink(None, Some(OUT), &real), Some(HDMI));
    assert_eq!(fallback_sink(None, Some(OUT), &[]), None, "no real sink: clear the key");
    let mut w = World::new(Some(OUT));
    w.real.clear();
    w.rescan();
    w.settle(with(|i| i.service_enabled = false), 0);
    assert_eq!(w.take_log(), [WriteDefault { sink: None, attempt: 0 }]);
    assert_eq!(w.configured, None);
}

#[test]
fn nothing_is_decided_before_the_graph_is_complete() {
    let mut w = World::new(Some(OUT));
    w.graph = GraphStatus::Syncing;
    let plan = w.plan_at(ON, 0);
    assert_eq!((plan.actions.len(), plan.state), (0, LocalMuteState::Engaging));
    assert_eq!(w.plan_at(with(|i| i.local_mute = false), 1).state, LocalMuteState::Off);
    w.graph = GraphStatus::NoMetadata;
    let plan = w.plan_at(ON, 2);
    assert_eq!((plan.actions.len(), plan.state), (0, LocalMuteState::Unavailable));
    assert_eq!(w.plan_at(with(|i| i.connected = false), 3).state, LocalMuteState::Waiting);
}

#[test]
fn a_failed_sink_is_unavailable_not_active() {
    let mut w = World::new(Some(SPEAKERS));
    w.failed = true;
    let plan = w.plan_at(ON, 0);
    assert_eq!(plan.state, LocalMuteState::Unavailable);
    assert!(plan.actions.is_empty(), "the shell retries on its tick");
    w.failed = false;
    assert_eq!(w.settle(ON, 2_000).state, LocalMuteState::Active);
}

#[test]
fn a_sink_removed_by_the_server_is_created_again() {
    let mut w = active_world();
    // Another client destroyed our node: WirePlumber falls back, configured still names ours.
    w.held = false;
    w.present = false;
    w.rescan();
    let plan = w.plan_at(ON, 100);
    assert_eq!(plan.state, LocalMuteState::Engaging);
    assert_eq!(plan.actions, [CreateSink]);
    assert_eq!(w.settle(ON, 110).state, LocalMuteState::Active);
    assert_eq!(w.take_log(), [CreateSink], "configured already ours: no write");
}

#[test]
fn a_replaced_metadata_object_forgets_pending_writes() {
    let mut w = World::new(Some(SPEAKERS));
    w.plan_at(ON, 0);
    w.announce();
    assert_eq!(w.plan_at(ON, 10).actions, [write(OUT)]);
    // WirePlumber restarted: the new metadata object restores the speakers from its state file.
    w.inflight.clear();
    w.policy.graph_reset();
    w.graph = GraphStatus::Syncing;
    assert!(w.plan_at(ON, 20).actions.is_empty());
    w.set_external(Some(SPEAKERS));
    w.graph = GraphStatus::Ready(w.at(30));
    let plan = w.plan_at(ON, 30);
    assert_eq!(plan.actions, [write(OUT)], "taken over again, no stale pending write");
    assert_ne!(plan.state, LocalMuteState::Manual);
    assert_eq!(w.settle(ON, 40).state, LocalMuteState::Active);
}

#[test]
fn reconnect_recreates_the_sink_without_a_false_manual_override() {
    let mut w = active_world();
    // PipeWire restarted: our node and pending writes are gone, the new graph is syncing.
    w.policy.graph_reset();
    w.held = false;
    w.present = false;
    w.configured = None;
    w.graph = GraphStatus::Syncing;
    assert!(w.plan_at(ON, 100).actions.is_empty());
    w.set_external(Some(OUT));
    w.graph = GraphStatus::Ready(w.at(150));
    w.rescan();
    let plan = w.plan_at(ON, 150);
    assert_eq!(plan.actions, [CreateSink]);
    assert_eq!(w.settle(ON, 200).state, LocalMuteState::Active);
}

#[test]
fn an_applied_takeover_without_an_echo_is_confirmed_by_a_resync() {
    let mut w = World::new(Some(SPEAKERS));
    w.plan_at(ON, 0);
    w.announce();
    assert_eq!(w.plan_at(ON, 0).actions, [write(OUT)]);
    // The server applied it, but the notification never reached us; a resend of the same value
    // is not echoed either.
    w.inflight.clear();
    w.configured = Some(OUT.to_owned());
    w.rescan();
    assert_eq!(w.plan_at(ON, 1_000).actions, [WriteDefault { sink: Some(OUT.to_owned()), attempt: 1 }]);
    w.inflight.clear();
    assert_eq!(w.plan_at(ON, 2_000).state, LocalMuteState::Engaging);
    assert_eq!(w.plan_at(ON, 3_000).actions, [Resync]);
    // The shell binds the metadata afresh: its initial values arrive after a reset.
    w.policy.graph_reset();
    w.graph = GraphStatus::Syncing;
    w.policy.configured_event(Some(OUT));
    w.graph = GraphStatus::Ready(w.at(3_050));
    let plan = w.plan_at(ON, 3_050);
    assert_eq!((plan.actions.as_slice(), plan.state), ([].as_slice(), LocalMuteState::Active));
    assert!(plan.unpin);
}

#[test]
fn a_restore_lost_at_the_timeout_never_overwrites_a_later_manual_pick() {
    let mut w = active_world();
    let off = with(|i| i.local_mute = false);
    assert_eq!(w.plan_at(off, 0).actions, [write(SPEAKERS)]);
    w.inflight.clear(); // the restore's echo is lost; WirePlumber keeps our sink
    assert!(w.plan_at(off, 1_500).actions.contains(&DestroySink(DestroyReason::Timeout)));
    w.inflight.clear(); // the resend is lost as well
    // The user picks HDMI in the panel.
    w.set_external(Some(HDMI));
    w.rescan();
    for ms in [2_500, 4_000, 8_000, 20_000] {
        let plan = w.plan_at(off, ms);
        assert!(plan.actions.is_empty(), "at {ms} ms: {:?}", plan.actions);
    }
    assert_eq!(w.configured.as_deref(), Some(HDMI));
}

#[test]
fn a_users_pick_drops_a_pending_restore_before_the_timeout() {
    let mut w = active_world();
    let off = with(|i| i.local_mute = false);
    assert_eq!(w.plan_at(off, 0).actions, [write(SPEAKERS)]);
    w.inflight.clear();
    w.set_external(Some(HDMI));
    w.rescan();
    for ms in [1_000, 3_000, 10_000] {
        assert!(!w.plan_at(off, ms).actions.iter().any(|a| matches!(a, WriteDefault { .. } | Resync)), "at {ms} ms");
    }
}

#[test]
fn clearing_every_default_while_active_is_not_left_active() {
    let mut w = active_world();
    // `(0, NULL, NULL, NULL)`: the shell drops its cached defaults and reports the removal.
    w.configured = None;
    w.effective = None;
    w.policy.configured_event(None);
    let plan = w.plan_at(ON, 100);
    assert_ne!(plan.state, LocalMuteState::Active);
    assert!(!plan.unpin);
    // WirePlumber publishes only a new effective default.
    w.effective = Some(SPEAKERS.to_owned());
    let plan = w.plan_at(ON, 200);
    assert_ne!(plan.state, LocalMuteState::Active);
    assert!(!plan.unpin);
}

impl World {
    fn volume_sink(&self) -> Option<&str> {
        self.policy.volume_sink(self.effective.as_deref(), &self.real)
    }
}

#[test]
fn pc_volume_controls_the_real_output_never_ours() {
    let w = World::new(Some(SPEAKERS));
    assert_eq!(w.volume_sink(), Some(SPEAKERS), "mode off: the default sink");
    let mut w = active_world();
    assert_eq!(w.effective.as_deref(), Some(OUT));
    // The speakers seen before the takeover, not the first real sink (HDMI).
    assert_eq!(w.volume_sink(), Some(SPEAKERS));
    // The release brings back exactly the output the PC volume was set on.
    w.settle(with(|i| i.local_mute = false), 100);
    assert_eq!(w.configured.as_deref(), Some(SPEAKERS));
    assert_eq!(w.volume_sink(), Some(SPEAKERS));
}

#[test]
fn pc_volume_target_follows_unplug_manual_pick_and_crash_fallback() {
    let mut w = active_world();
    // The restore target unplugged while active: the next real sink, never ours.
    w.real.retain(|s| *s != SPEAKERS);
    assert_eq!(w.volume_sink(), Some(HDMI));
    w.real.clear();
    assert_eq!(w.volume_sink(), None, "no real sink: nothing to control");
    // A manual pick moves the default (and so the PC volume) to the user's output.
    let mut w = active_world();
    w.set_external(Some(HDMI));
    w.rescan();
    assert_eq!(w.volume_sink(), Some(HDMI));
    // A crash leftover adopted as is: the remembered output from settings.
    let mut w = World::new(Some(OUT));
    w.real.push(USB);
    w.effective = Some(OUT.to_owned());
    assert_eq!(w.volume_sink(), Some(HDMI), "nothing known: the first real sink");
    w.policy.remember(Some(USB.to_owned()));
    assert_eq!(w.volume_sink(), Some(USB));
}
