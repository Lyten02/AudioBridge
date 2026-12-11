//! Pure decision core of the Linux «Только на телефоне» mode (local mute): when AudioBridge's own
//! null sink `audiobridge_out` exists and is the configured default sink. No I/O; time comes in.
//! Invariants: active only while local_mute && service && pc_audio && connected (plus a 3 s grace
//! after the phone drops); the real default is restored *before* the sink is destroyed; a manual
//! switch to another sink is respected until local_mute/pc_audio toggles or the phone reconnects.

use std::time::{Duration, Instant};

use super::local_out::LOCAL_SINK_NAME;

/// How long a dropped phone keeps the mode active (network blips must not wake the speakers).
pub const GRACE: Duration = Duration::from_secs(3);
/// How long a restore of the default may stay unconfirmed before the sink is destroyed anyway.
pub const RESTORE_TIMEOUT: Duration = Duration::from_secs(1);

/// What the user and the session want.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Inputs {
    pub local_mute: bool,
    /// False during shutdown: everything is undone at once.
    pub service_enabled: bool,
    pub pc_audio: bool,
    pub connected: bool,
}

/// What the PipeWire graph shows right now.
#[derive(Clone, Copy, Debug)]
pub struct Observed<'a> {
    /// `default.configured.audio.sink`: the user's (or our) choice, may name an absent node.
    pub configured: Option<&'a str>,
    /// `default.audio.sink`: what WirePlumber actually uses.
    pub effective: Option<&'a str>,
    /// We hold the `audiobridge_out` proxy.
    pub sink_held: bool,
    /// The registry lists `audiobridge_out`.
    pub sink_present: bool,
    /// Present real sinks (not ours), stable order; the first one is the last-resort fallback.
    pub real_sinks: &'a [&'a str],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    CreateSink,
    SetDefaultOurs,
    /// Drop app streams' explicit `target.*` so they follow the (now our) default.
    UnpinAppStreams,
    /// Make this sink the configured default again; `None` = no real sink: clear the key.
    RestoreDefault(Option<String>),
    DestroySink,
}

/// The mode as the UI shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LocalMuteState {
    #[default]
    Off,
    /// Switched on, waiting for the phone / «Звук ПК».
    Waiting,
    /// Our sink is (or is becoming) the default: the speakers are silent.
    Active,
    /// The user picked another output while active; left alone until the next toggle/connection.
    Manual,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Plan {
    pub actions: Vec<Action>,
    /// Call `plan` again at this moment even if nothing else happens.
    pub wake_at: Option<Instant>,
    pub state: LocalMuteState,
}

#[derive(Debug, Default)]
pub struct LocalPolicy {
    prev: Option<Inputs>,
    manual_override: bool,
    /// Active and the configured default is ours: a later change away from it is the user's.
    engaged: bool,
    was_active: bool,
    set_pending: bool,
    unpinned: bool,
    restore_since: Option<Instant>,
    disconnected_since: Option<Instant>,
    /// The last real sink the user configured, the restore target.
    last_real: Option<String>,
}

impl LocalPolicy {
    /// Seeds the restore target (the remembered default from settings, e.g. after a crash).
    pub fn remember(&mut self, sink: Option<String>) {
        if self.last_real.is_none() {
            self.last_real = sink.filter(|s| s != LOCAL_SINK_NAME);
        }
    }

    /// A new PipeWire connection: our node and pending writes died with the old one.
    pub fn reconnected(&mut self) {
        self.engaged = false;
        self.set_pending = false;
        self.unpinned = false;
        self.restore_since = None;
    }

    /// Nothing left to undo: no sink held and the default is not ours (or WirePlumber never
    /// confirmed the restore in time).
    pub fn settled(&self, obs: &Observed, now: Instant) -> bool {
        let restore_given_up = self.restore_since.is_some_and(|t| now >= t + RESTORE_TIMEOUT);
        !obs.sink_held && (obs.configured != Some(LOCAL_SINK_NAME) || restore_given_up)
    }

    pub fn plan(&mut self, inputs: Inputs, obs: &Observed, now: Instant) -> Plan {
        self.track_edges(inputs, now);
        self.track_configured(obs);
        let (active, grace_until) = self.active(inputs, now);
        self.was_active = active;
        let mut plan = Plan { actions: Vec::new(), wake_at: grace_until, state: LocalMuteState::Active };
        if active {
            self.activate(obs, &mut plan.actions);
        } else {
            plan.wake_at = self.release(obs, now, &mut plan.actions);
            plan.state = match (inputs.local_mute, self.manual_override) {
                (false, _) => LocalMuteState::Off,
                (true, true) => LocalMuteState::Manual,
                (true, false) => LocalMuteState::Waiting,
            };
        }
        plan
    }

    /// Toggles and a new phone connection end a manual override.
    fn track_edges(&mut self, inputs: Inputs, now: Instant) {
        let prev = self.prev.replace(inputs).unwrap_or(inputs);
        if prev.local_mute != inputs.local_mute || prev.pc_audio != inputs.pc_audio {
            self.manual_override = false;
        }
        if inputs.connected {
            // A blip shorter than the grace is the same connection, not a new one.
            if !prev.connected && self.disconnected_since.is_none_or(|t| now >= t + GRACE) {
                self.manual_override = false;
            }
            self.disconnected_since = None;
        } else if self.disconnected_since.is_none() {
            self.disconnected_since = Some(now);
        }
    }

    fn track_configured(&mut self, obs: &Observed) {
        let Some(configured) = obs.configured else { return };
        if configured == LOCAL_SINK_NAME {
            self.set_pending = false;
            return;
        }
        if obs.real_sinks.contains(&configured) {
            self.last_real = Some(configured.to_owned());
        }
        if self.engaged {
            // We only move the default away after clearing `engaged`: this was the user.
            self.manual_override = true;
            self.engaged = false;
        }
    }

    /// Whether the mode should be active now, and until when a phone drop is tolerated.
    fn active(&self, inputs: Inputs, now: Instant) -> (bool, Option<Instant>) {
        let wanted = inputs.local_mute && inputs.service_enabled && inputs.pc_audio && !self.manual_override;
        if !wanted {
            return (false, None);
        }
        if inputs.connected {
            return (true, None);
        }
        match self.disconnected_since {
            Some(since) if self.was_active && now < since + GRACE => (true, Some(since + GRACE)),
            _ => (false, None),
        }
    }

    fn activate(&mut self, obs: &Observed, actions: &mut Vec<Action>) {
        self.restore_since = None;
        if obs.configured == Some(LOCAL_SINK_NAME) {
            self.engaged = true;
        }
        if !obs.sink_held {
            self.set_pending = false;
            actions.push(Action::CreateSink);
        } else if obs.sink_present && obs.configured != Some(LOCAL_SINK_NAME) && !self.set_pending {
            self.set_pending = true;
            actions.push(Action::SetDefaultOurs);
        }
        if self.engaged && obs.effective == Some(LOCAL_SINK_NAME) && !self.unpinned {
            self.unpinned = true;
            actions.push(Action::UnpinAppStreams);
        }
    }

    /// Restore first, destroy only once the default is no longer ours (or the restore timed out).
    fn release(&mut self, obs: &Observed, now: Instant, actions: &mut Vec<Action>) -> Option<Instant> {
        self.engaged = false;
        self.set_pending = false;
        self.unpinned = false;
        if obs.configured != Some(LOCAL_SINK_NAME) {
            self.restore_since = None;
            if obs.sink_held {
                actions.push(Action::DestroySink);
            }
            return None;
        }
        let Some(since) = self.restore_since else {
            self.restore_since = Some(now);
            actions.push(Action::RestoreDefault(self.restore_target(obs)));
            return Some(now + RESTORE_TIMEOUT);
        };
        let deadline = since + RESTORE_TIMEOUT;
        match (obs.sink_held, now >= deadline) {
            (true, true) => {
                actions.push(Action::DestroySink);
                None
            }
            (true, false) => Some(deadline),
            (false, _) => None,
        }
    }

    /// The remembered sink if present, else WirePlumber's real fallback, else any real sink.
    fn restore_target(&self, obs: &Observed) -> Option<String> {
        let real = |name: &&str| obs.real_sinks.contains(name);
        self.last_real
            .as_deref()
            .filter(real)
            .or(obs.effective.filter(real))
            .or(obs.real_sinks.first().copied())
            .map(str::to_owned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Action::*;

    const SPEAKERS: &str = "alsa_output.speakers";
    const HDMI: &str = "alsa_output.hdmi";
    const REAL: &[&str] = &[HDMI, SPEAKERS];

    const ON: Inputs = Inputs { local_mute: true, service_enabled: true, pc_audio: true, connected: true };

    /// A tiny graph simulator: applies actions the way PipeWire/WirePlumber would.
    struct World {
        policy: LocalPolicy,
        configured: Option<String>,
        held: bool,
        present: bool,
        t0: Instant,
        log: Vec<Action>,
    }

    impl World {
        fn new(configured: &str) -> Self {
            let mut policy = LocalPolicy::default();
            policy.remember(Some(SPEAKERS.to_owned()));
            Self {
                policy,
                configured: Some(configured.to_owned()),
                held: false,
                present: false,
                t0: Instant::now(),
                log: Vec::new(),
            }
        }

        /// WirePlumber falls back to the speakers while the configured node is absent.
        fn effective(configured: Option<&str>, present: bool) -> Option<&str> {
            match configured {
                Some(LOCAL_SINK_NAME) if !present => Some(SPEAKERS),
                c => c,
            }
        }

        fn plan_at(&mut self, inputs: Inputs, ms: u64) -> Plan {
            let configured = self.configured.as_deref();
            let obs = Observed {
                configured,
                effective: Self::effective(configured, self.present),
                sink_held: self.held,
                sink_present: self.present,
                real_sinks: REAL,
            };
            let plan = self.policy.plan(inputs, &obs, self.t0 + Duration::from_millis(ms));
            self.log.extend(plan.actions.iter().cloned());
            plan
        }

        /// Plans, then lets the graph react, until nothing changes (same instant).
        fn settle(&mut self, inputs: Inputs, ms: u64) -> Plan {
            loop {
                let plan = self.plan_at(inputs, ms);
                if plan.actions.is_empty() {
                    return plan;
                }
                for a in &plan.actions {
                    match a {
                        CreateSink => {
                            self.held = true;
                            self.present = true;
                        }
                        SetDefaultOurs => self.configured = Some(LOCAL_SINK_NAME.to_owned()),
                        UnpinAppStreams => {}
                        RestoreDefault(t) => self.configured = t.clone(),
                        DestroySink => {
                            self.held = false;
                            self.present = false;
                        }
                    }
                }
            }
        }

        fn take_log(&mut self) -> Vec<Action> {
            std::mem::take(&mut self.log)
        }
    }

    fn with(f: impl FnOnce(&mut Inputs)) -> Inputs {
        let mut i = ON;
        f(&mut i);
        i
    }

    fn active_world() -> World {
        let mut w = World::new(SPEAKERS);
        assert_eq!(w.settle(ON, 0).state, LocalMuteState::Active);
        assert_eq!(w.take_log(), [CreateSink, SetDefaultOurs, UnpinAppStreams]);
        w
    }

    #[test]
    fn switches_on_in_order_and_off_restores_before_destroying() {
        let mut w = active_world();
        assert_eq!(w.configured.as_deref(), Some(LOCAL_SINK_NAME));
        // Off: the restore comes alone; the sink stays until the default is confirmed real.
        let off = with(|i| i.local_mute = false);
        let plan = w.plan_at(off, 10);
        assert_eq!(plan.actions, [RestoreDefault(Some(SPEAKERS.to_owned()))]);
        assert_eq!(plan.state, LocalMuteState::Off);
        assert!(w.held);
        assert!(w.plan_at(off, 20).actions.is_empty(), "no destroy before the restore is seen");
        w.configured = Some(SPEAKERS.to_owned());
        assert_eq!(w.plan_at(off, 30).actions, [DestroySink]);
    }

    #[test]
    fn waits_for_the_sink_to_appear_before_taking_the_default() {
        let mut w = World::new(SPEAKERS);
        assert_eq!(w.plan_at(ON, 0).actions, [CreateSink]);
        w.held = true;
        assert!(w.plan_at(ON, 5).actions.is_empty(), "not in the registry yet");
        w.present = true;
        assert_eq!(w.plan_at(ON, 10).actions, [SetDefaultOurs]);
        assert!(w.plan_at(ON, 15).actions.is_empty(), "one write until it is echoed");
    }

    #[test]
    fn phone_drop_keeps_the_speakers_silent_for_the_grace_then_restores() {
        let mut w = active_world();
        let gone = with(|i| i.connected = false);
        let plan = w.plan_at(gone, 1_000);
        assert!(plan.actions.is_empty());
        assert_eq!(plan.state, LocalMuteState::Active);
        assert_eq!(plan.wake_at, Some(w.t0 + Duration::from_millis(4_000)));
        assert!(w.plan_at(gone, 3_999).actions.is_empty());
        assert_eq!(w.settle(gone, 4_000).state, LocalMuteState::Waiting);
        assert_eq!(w.take_log(), [RestoreDefault(Some(SPEAKERS.to_owned())), DestroySink]);
        // The phone comes back later: the mode resumes.
        w.settle(ON, 10_000);
        assert_eq!(w.take_log(), [CreateSink, SetDefaultOurs, UnpinAppStreams]);
    }

    #[test]
    fn phone_back_within_the_grace_touches_nothing() {
        let mut w = active_world();
        w.settle(with(|i| i.connected = false), 1_000);
        let plan = w.settle(ON, 2_000);
        assert_eq!(plan.state, LocalMuteState::Active);
        assert_eq!(plan.wake_at, None);
        assert!(w.take_log().is_empty(), "no restore, no destroy, no re-create");
        // The old grace deadline passing must not release anything either.
        assert!(w.plan_at(ON, 4_500).actions.is_empty());
    }

    #[test]
    fn pc_audio_local_mute_or_service_off_release_at_once() {
        for off in [with(|i| i.pc_audio = false), with(|i| i.local_mute = false), with(|i| i.service_enabled = false)] {
            let mut w = active_world();
            let plan = w.plan_at(off, 10);
            assert_eq!(plan.actions, [RestoreDefault(Some(SPEAKERS.to_owned()))], "{off:?}");
            assert_eq!(plan.wake_at, Some(w.t0 + Duration::from_millis(10) + RESTORE_TIMEOUT));
            w.configured = Some(SPEAKERS.to_owned()); // WirePlumber echoes the restore
            w.settle(off, 20);
            assert_eq!(w.take_log(), [RestoreDefault(Some(SPEAKERS.to_owned())), DestroySink], "{off:?}");
            assert!(!w.held);
        }
    }

    #[test]
    fn unconfirmed_restore_destroys_after_the_timeout_and_then_counts_as_settled() {
        let mut w = active_world();
        let stop = with(|i| i.service_enabled = false);
        assert_eq!(w.plan_at(stop, 0).actions, [RestoreDefault(Some(SPEAKERS.to_owned()))]);
        // WirePlumber never echoes the write.
        assert!(w.plan_at(stop, 999).actions.is_empty());
        assert_eq!(w.plan_at(stop, 1_000).actions, [DestroySink]);
        w.held = false;
        w.present = false;
        let obs = Observed {
            configured: w.configured.as_deref(),
            effective: None,
            sink_held: false,
            sink_present: false,
            real_sinks: REAL,
        };
        assert!(w.policy.settled(&obs, w.t0 + Duration::from_millis(1_000)));
        assert!(!w.policy.settled(&Observed { sink_held: true, ..obs }, w.t0 + Duration::from_millis(1_000)));
    }

    #[test]
    fn manual_switch_is_respected_and_remembered() {
        let mut w = active_world();
        w.configured = Some(HDMI.to_owned()); // Quickshell: the user picked the monitor's speakers
        let plan = w.settle(ON, 100);
        assert_eq!(plan.state, LocalMuteState::Manual);
        assert_eq!(w.take_log(), [DestroySink], "no fight for the default, no restore over the user's choice");
        assert_eq!(w.configured.as_deref(), Some(HDMI));
        assert!(w.settle(ON, 5_000).actions.is_empty());
        // A short phone blip is the same connection.
        w.settle(with(|i| i.connected = false), 6_000);
        assert_eq!(w.settle(ON, 7_000).state, LocalMuteState::Manual);
        assert!(w.take_log().is_empty());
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
            w.configured = Some(HDMI.to_owned());
            assert_eq!(w.settle(ON, 100).state, LocalMuteState::Manual, "case {n}");
            let at = reset(&mut w);
            w.take_log();
            assert_eq!(w.settle(ON, at + 100).state, LocalMuteState::Active, "case {n}");
            assert_eq!(w.take_log(), [CreateSink, SetDefaultOurs, UnpinAppStreams], "case {n}");
        }
    }

    #[test]
    fn crash_leftover_default_is_restored_at_start_when_inactive() {
        for inputs in [with(|i| i.local_mute = false), with(|i| i.connected = false)] {
            let mut w = World::new(LOCAL_SINK_NAME); // a SIGKILL left configured = ours
            assert_ne!(w.settle(inputs, 0).state, LocalMuteState::Active);
            assert_eq!(w.take_log(), [RestoreDefault(Some(SPEAKERS.to_owned()))], "{inputs:?}");
            assert_eq!(w.configured.as_deref(), Some(SPEAKERS));
        }
    }

    #[test]
    fn crash_leftover_is_adopted_when_the_mode_is_wanted() {
        let mut w = World::new(LOCAL_SINK_NAME);
        assert_eq!(w.settle(ON, 0).state, LocalMuteState::Active);
        assert_eq!(w.take_log(), [CreateSink, UnpinAppStreams], "already the default: no second write");
    }

    #[test]
    fn missing_remembered_sink_falls_back_to_a_real_one() {
        let mut policy = LocalPolicy::default();
        policy.remember(Some("alsa_output.usb_gone".to_owned()));
        let obs = |effective| Observed {
            configured: Some(LOCAL_SINK_NAME),
            effective,
            sink_held: false,
            sink_present: false,
            real_sinks: REAL,
        };
        let off = with(|i| i.local_mute = false);
        let now = Instant::now();
        // WirePlumber's own fallback first...
        assert_eq!(policy.plan(off, &obs(Some(SPEAKERS)), now).actions, [RestoreDefault(Some(SPEAKERS.to_owned()))]);
        // ...else the first real sink, never ours.
        let mut policy = LocalPolicy::default();
        assert_eq!(policy.plan(off, &obs(Some(LOCAL_SINK_NAME)), now).actions, [RestoreDefault(Some(HDMI.to_owned()))]);
        // No real sink at all: clear the key instead of pointing at ours.
        let mut policy = LocalPolicy::default();
        let none = Observed { real_sinks: &[], ..obs(None) };
        assert_eq!(policy.plan(off, &none, now).actions, [RestoreDefault(None)]);
    }

    #[test]
    fn reconnect_recreates_the_sink_without_a_false_manual_override() {
        let mut w = active_world();
        // PipeWire restarted: our node is gone, the new graph has not reported metadata yet.
        w.policy.reconnected();
        w.held = false;
        w.present = false;
        w.configured = None;
        let plan = w.plan_at(ON, 100);
        assert_eq!(plan.state, LocalMuteState::Active);
        assert_eq!(plan.actions, [CreateSink]);
    }
}
