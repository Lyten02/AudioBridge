//! Pure decision core of the Linux «Только на телефоне» mode (local mute): when AudioBridge's own
//! null sink `audiobridge_out` exists and is the configured default sink. No I/O; time comes in.
//! Invariants:
//! - active only while local_mute && service && pc_audio && connected (plus a 3 s grace after the
//!   phone drops), and nothing is decided before the graph's initial snapshot is complete;
//! - every `default.configured.audio.sink` write is matched with its own echo, so a late echo of
//!   ours is never taken for the user's choice; unechoed writes are resent once, then the metadata is re-read (a
//!   value the server already holds is never echoed again); a foreign value or a release timeout
//!   drops a pending restore so it is never written over the user's later pick;
//! - release restores the real default (the live one seen right before taking over) first and
//!   destroys the sink only once the default and the app links left it (or after a timeout);
//! - a manual switch to another sink is respected until local_mute/pc_audio toggles or the phone
//!   reconnects; `Active` is reported only for a confirmed configured+effective takeover.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use super::local_out::LOCAL_SINK_NAME;

/// How long a dropped phone keeps the mode active (network blips must not wake the speakers).
pub const GRACE: Duration = Duration::from_secs(3);
/// First resend delay of an unechoed metadata write; doubles per attempt up to [`WRITE_RETRY_MAX`].
pub const WRITE_RETRY: Duration = Duration::from_secs(1);
const WRITE_RETRY_MAX: Duration = Duration::from_secs(8);
/// Emergency bound of a release: the sink goes even though the default or app links still use it.
pub const RELEASE_TIMEOUT: Duration = Duration::from_millis(1500);
/// After the graph became readable, how long a missing remembered sink may still be appearing
/// (ALSA/BlueZ nodes come after the metadata) before a crash leftover is restored elsewhere.
pub const FALLBACK_SETTLE: Duration = Duration::from_secs(2);

/// What the user and the session want.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Inputs {
    pub local_mute: bool,
    /// False during shutdown: everything is undone at once.
    pub service_enabled: bool,
    pub pc_audio: bool,
    pub connected: bool,
}

/// Whether the graph can be trusted yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphStatus {
    /// No `default` metadata (WirePlumber not running or gone): defaults can't be read or written.
    NoMetadata,
    /// The registry and metadata snapshot is still arriving.
    Syncing,
    /// Complete since this moment.
    Ready(Instant),
}

/// What the PipeWire graph shows right now.
#[derive(Clone, Copy, Debug)]
pub struct Observed<'a> {
    pub graph: GraphStatus,
    /// `default.configured.audio.sink`: the user's (or our) choice, may name an absent node.
    pub configured: Option<&'a str>,
    /// `default.audio.sink`: what WirePlumber actually uses.
    pub effective: Option<&'a str>,
    /// We hold the `audiobridge_out` proxy.
    pub sink_held: bool,
    /// The registry lists our `audiobridge_out`.
    pub sink_present: bool,
    /// Creating it failed or the server removed it; the shell retries later.
    pub sink_failed: bool,
    /// App playback streams are still linked into `audiobridge_out`.
    pub sink_in_use: bool,
    /// Present real sinks (not ours), stable order; the first one is the last-resort fallback.
    pub real_sinks: &'a [&'a str],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DestroyReason {
    /// The default and every app link left the sink: nothing plays into it any more.
    Released,
    /// [`RELEASE_TIMEOUT`] passed without that confirmation.
    Timeout,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    CreateSink,
    /// Write `default.configured.audio.sink`: ours to take over, a real sink to restore, `None`
    /// to clear the key. `attempt` > 0 resends a write whose echo never came.
    WriteDefault { sink: Option<String>, attempt: u32 },
    DestroySink(DestroyReason),
    /// Re-read the `default` metadata from scratch (a fresh bind enumerates every key): a write
    /// the server already holds is not echoed again, so a lost notification would never be
    /// confirmed by resending. The shell then calls [`LocalPolicy::graph_reset`].
    Resync,
}

/// The mode as the UI shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LocalMuteState {
    #[default]
    Off,
    /// Switched on, waiting for the phone / «Звук ПК».
    Waiting,
    /// Taking over the output: not confirmed yet, the speakers may still play.
    Engaging,
    /// Confirmed: `audiobridge_out` is the configured and the effective default sink.
    Active,
    /// The phone dropped; the device output comes back when the grace ends.
    Grace,
    /// The user picked another output while active; left alone until the next toggle/connection.
    Manual,
    /// The sink can't be created or PipeWire/WirePlumber is unavailable; retried.
    Unavailable,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Plan {
    pub actions: Vec<Action>,
    /// Call `plan` again at this moment even if nothing else happens.
    pub wake_at: Option<Instant>,
    pub state: LocalMuteState,
    /// The takeover is confirmed: app streams pinned elsewhere may be unpinned now.
    pub unpin: bool,
}

impl Plan {
    fn new(state: LocalMuteState) -> Self {
        Self { actions: Vec::new(), wake_at: None, state, unpin: false }
    }

    fn wake(&mut self, at: Option<Instant>) {
        if let Some(at) = at {
            self.wake_at = Some(self.wake_at.map_or(at, |w| w.min(at)));
        }
    }
}

/// One of our metadata writes, until its echo arrives.
#[derive(Debug)]
struct Write {
    sink: Option<String>,
    at: Instant,
    attempt: u32,
}

#[derive(Debug, Default)]
pub struct LocalPolicy {
    prev: Option<Inputs>,
    manual_override: bool,
    /// This activation saw its takeover land: a later foreign value is the user's choice.
    engaged: bool,
    was_active: bool,
    /// Our writes in order; each leaves with its own echo.
    writes: VecDeque<Write>,
    /// The release (or crash-leftover restore) started at this moment.
    release_since: Option<Instant>,
    disconnected_since: Option<Instant>,
    /// The real output to bring back: the live one seen right before the takeover, later
    /// replaced by the user's own configured choices.
    restore_to: Option<String>,
    /// From settings: the restore target after a crash, when nothing live is known.
    remembered: Option<String>,
}

impl LocalPolicy {
    /// Seeds the crash fallback (the remembered user playback device from settings).
    pub fn remember(&mut self, sink: Option<String>) {
        self.remembered = sink.filter(|s| s != LOCAL_SINK_NAME);
    }

    /// A new PipeWire connection or a new `default` metadata object: pending writes and what was
    /// confirmed died with the old one.
    pub fn graph_reset(&mut self) {
        self.writes.clear();
        self.engaged = false;
        self.release_since = None;
    }

    /// Every `default.configured.audio.sink` event in order (`None` = the key was removed),
    /// including the initial values of a newly bound metadata object.
    pub fn configured_event(&mut self, value: Option<&str>) {
        let own = self.writes.iter().position(|w| w.sink.as_deref() == value);
        if let Some(i) = own {
            // Earlier writes without an echo were superseded; this one landed.
            self.writes.drain(..=i);
        }
        if value == Some(LOCAL_SINK_NAME) {
            if own.is_some() && self.writes.is_empty() {
                self.engaged = true;
            }
            return;
        }
        let was_engaged = std::mem::take(&mut self.engaged);
        if own.is_some() {
            return;
        }
        // The user's own choice supersedes a restore still waiting for its echo: resending it
        // would write the old output over the new one.
        self.writes.retain(|w| w.sink.as_deref() == Some(LOCAL_SINK_NAME));
        if let Some(sink) = value {
            self.restore_to = Some(sink.to_owned());
        }
        if was_engaged {
            self.manual_override = true;
        }
    }

    /// The real output the PC volume controls («Громкость компьютера», its mute, `PcState`):
    /// the effective default, unless that is our `audiobridge_out`; then the output a release
    /// would bring back (the restore target or the remembered one if present, else the first real
    /// sink), so a level set while the mode is on is the one heard after it. Never ours: nobody
    /// hears it, and its level must not reach the phone. `None` without a real sink.
    pub fn volume_sink<'a>(&'a self, effective: Option<&'a str>, real: &[&'a str]) -> Option<&'a str> {
        if effective != Some(LOCAL_SINK_NAME) {
            return effective;
        }
        self.preferred().into_iter().flatten().find(|p| real.contains(p)).or(real.first().copied())
    }

    /// Restore candidates in order: the live snapshot or the user's later pick, then settings'.
    fn preferred(&self) -> [Option<&str>; 2] {
        [self.restore_to.as_deref(), self.remembered.as_deref()]
    }

    /// Nothing left to undo (or the release gave up): the shutdown may finish.
    pub fn settled(&self, obs: &Observed, now: Instant) -> bool {
        if obs.sink_held {
            return false;
        }
        let undone = self.writes.is_empty() && obs.configured != Some(LOCAL_SINK_NAME);
        undone || self.release_since.is_some_and(|t| now >= t + RELEASE_TIMEOUT)
    }

    pub fn plan(&mut self, inputs: Inputs, obs: &Observed, now: Instant) -> Plan {
        self.track_edges(inputs, now);
        let (active, grace_until) = self.active(inputs, now);
        let GraphStatus::Ready(ready_at) = obs.graph else {
            // Nothing is decided on a partial graph: a sink missing now may still be announced.
            let state = match (active, obs.graph) {
                (false, _) => self.idle_state(inputs),
                (true, GraphStatus::NoMetadata) => LocalMuteState::Unavailable,
                (true, _) => LocalMuteState::Engaging,
            };
            return Plan::new(state);
        };
        self.was_active = active;
        if !active {
            let mut plan = Plan::new(self.idle_state(inputs));
            self.release(inputs, obs, ready_at, now, &mut plan);
            return plan;
        }
        let mut plan = Plan::new(LocalMuteState::Engaging);
        self.activate(obs, now, &mut plan);
        let confirmed = self.engaged
            && obs.sink_present
            && obs.configured == Some(LOCAL_SINK_NAME)
            && obs.effective == Some(LOCAL_SINK_NAME);
        plan.unpin = confirmed;
        plan.state = if obs.sink_failed {
            LocalMuteState::Unavailable
        } else if grace_until.is_some() {
            LocalMuteState::Grace
        } else if confirmed {
            LocalMuteState::Active
        } else {
            LocalMuteState::Engaging
        };
        plan.wake(grace_until);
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

    fn idle_state(&self, inputs: Inputs) -> LocalMuteState {
        match (inputs.local_mute, self.manual_override) {
            (false, _) => LocalMuteState::Off,
            (true, true) => LocalMuteState::Manual,
            (true, false) => LocalMuteState::Waiting,
        }
    }

    /// Where the configured default ends up once our writes in flight land.
    fn expected<'a>(&'a self, obs: &Observed<'a>) -> Option<&'a str> {
        self.writes.back().map_or(obs.configured, |w| w.sink.as_deref())
    }

    fn activate(&mut self, obs: &Observed, now: Instant, plan: &mut Plan) {
        self.release_since = None;
        if !obs.sink_held {
            if !obs.sink_failed {
                plan.actions.push(Action::CreateSink);
            }
            return;
        }
        if !obs.sink_present {
            return; // not in the registry yet: WirePlumber can't use it
        }
        if self.expected(obs) == Some(LOCAL_SINK_NAME) {
            self.resend_due(now, plan);
        } else {
            self.snapshot(obs);
            self.write(Some(LOCAL_SINK_NAME.to_owned()), now, plan);
        }
        if self.writes.is_empty() && obs.configured == Some(LOCAL_SINK_NAME) {
            // Also a crash leftover adopted as is.
            self.engaged = true;
        }
    }

    /// The live real output right before the takeover is what comes back on release.
    fn snapshot(&mut self, obs: &Observed) {
        let real = |name: &&str| obs.real_sinks.contains(name);
        if let Some(live) = obs.configured.filter(real).or(obs.effective.filter(real)) {
            self.restore_to = Some(live.to_owned());
        }
    }

    /// Restore first; destroy only once the default and the app links left the sink.
    fn release(&mut self, inputs: Inputs, obs: &Observed, ready_at: Instant, now: Instant, plan: &mut Plan) {
        self.engaged = false;
        let restore = self.expected(obs) == Some(LOCAL_SINK_NAME);
        if !obs.sink_held && !restore && self.writes.is_empty() {
            self.release_since = None;
            return;
        }
        let since = *self.release_since.get_or_insert(now);
        if restore {
            let settle = (!obs.sink_held && inputs.service_enabled).then_some(ready_at + FALLBACK_SETTLE);
            match self.restore_target(obs, settle, now) {
                Ok(target) => self.write(target, now, plan),
                Err(later) => plan.wake(Some(later)),
            }
        } else {
            self.resend_due(now, plan);
        }
        if !obs.sink_held {
            return;
        }
        let left = self.writes.is_empty()
            && obs.configured != Some(LOCAL_SINK_NAME)
            && obs.effective != Some(LOCAL_SINK_NAME)
            && !obs.sink_in_use;
        let deadline = since + RELEASE_TIMEOUT;
        if left {
            plan.actions.push(Action::DestroySink(DestroyReason::Released));
        } else if now >= deadline {
            plan.actions.push(Action::DestroySink(DestroyReason::Timeout));
            // A restore never echoed is stale now: re-decided from what the graph shows next.
            self.writes.clear();
        } else {
            plan.wake(Some(deadline));
        }
    }

    /// The live snapshot or the user's later pick, else the remembered one, else WirePlumber's
    /// real fallback, else any real sink. A fallback waits until `settle` (if given) so a
    /// remembered sink that is still being announced isn't skipped.
    fn restore_target(&self, obs: &Observed, settle: Option<Instant>, now: Instant) -> Result<Option<String>, Instant> {
        let preferred = self.preferred();
        if let Some(found) = preferred.into_iter().flatten().find(|p| obs.real_sinks.contains(p)) {
            return Ok(Some(found.to_owned()));
        }
        if let Some(until) = settle.filter(|t| now < *t && preferred.iter().any(Option::is_some)) {
            return Err(until);
        }
        Ok(fallback_sink(None, obs.effective, obs.real_sinks).map(str::to_owned))
    }

    fn write(&mut self, sink: Option<String>, now: Instant, plan: &mut Plan) {
        plan.actions.push(Action::WriteDefault { sink: sink.clone(), attempt: 0 });
        plan.wake(Some(now + WRITE_RETRY));
        self.writes.push_back(Write { sink, at: now, attempt: 0 });
    }

    /// Resends our newest write if its echo is overdue (lost write, WirePlumber restarting).
    fn resend_due(&mut self, now: Instant, plan: &mut Plan) {
        let Some(last) = self.writes.back_mut() else { return };
        let due = last.at + retry_delay(last.attempt);
        if now < due {
            plan.wake(Some(due));
            return;
        }
        last.attempt += 1;
        last.at = now;
        if last.attempt > 1 {
            // The resend went unechoed too: the server may hold the value already.
            plan.actions.push(Action::Resync);
        } else {
            plan.actions.push(Action::WriteDefault { sink: last.sink.clone(), attempt: last.attempt });
        }
        plan.wake(Some(now + retry_delay(last.attempt)));
    }
}

fn retry_delay(attempt: u32) -> Duration {
    WRITE_RETRY.saturating_mul(1 << attempt.min(3)).min(WRITE_RETRY_MAX)
}

/// The sink to make the default when ours goes: `preferred` if present, else WirePlumber's real
/// fallback (`effective`), else the first real sink; `None` = no real sink (clear the key).
/// Shared with the one-shot crash recovery.
pub fn fallback_sink<'a>(preferred: Option<&'a str>, effective: Option<&'a str>, real: &[&'a str]) -> Option<&'a str> {
    let present = |name: &&str| real.contains(name);
    preferred.filter(present).or(effective.filter(present)).or(real.first().copied())
}

#[cfg(test)]
#[path = "local_policy_tests.rs"]
mod tests;
