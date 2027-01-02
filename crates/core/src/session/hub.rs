//! Phone side: one iroh endpoint, one connection task per paired PC. PC audio of all PCs is
//! mixed (per-PC jitter buffer and drift compensation); the mic fans out to every PC that
//! demands it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use iroh::endpoint::{Connection, ConnectionError, RecvStream, SendStream, VarInt};
use iroh::Endpoint;
use parking_lot::Mutex;
use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;
use tracing::Instrument;
use tokio::task::JoinHandle;

use super::{
    clear_connection_status, net, recv_media, retry::RetrySchedule, send_control, spawn_control_reader, stats_loop,
    ConnState, Dir, HubConfig, HubStatus, Media, NetOptions, PeerStatus, Status, StatusCell, CLOSE_SHUTDOWN,
};
use crate::audio::tx::TxStats;
use crate::audio::{CaptureHandle, IncomingStream, OutgoingStream, PlayoutHandle, RxSlot};
use crate::pairing::PairingInfo;
use crate::proto::{
    ControlMsg, DatagramHeader, HeadsetControls, Os, PacketKind, PcControls, PcExtra, PcRequest, PeerInfo,
    PhoneControls, PhoneExtra, PhoneRequest, StreamId, ALPN, DATAGRAM_HEADER_LEN, MIN_PROTOCOL_VERSION,
    REJECT_VERSION,
};

/// Maximum number of simultaneously paired PCs.
pub const MAX_PEERS: usize = 8;
/// Audio slots: a removed PC keeps its slot until its task has fully stopped, so up to
/// `MAX_PEERS` more can be in flight while new PCs are added.
const SLOTS: usize = 2 * MAX_PEERS;

const MIC_BITRATE: i32 = 64_000;
const MIC_COMPLEXITY: i32 = 5;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const HELLO_TIMEOUT: Duration = Duration::from_secs(10);
/// A PC that rejected our protocol version is dialed with the old one this long before the new one
/// is tried again (sooner if it announced a shutdown: it may come back updated).
const OLD_PC_MEMORY: Duration = Duration::from_secs(30 * 60);
/// While another PC is connected the radio is in use anyway: resting PCs are still tried this often.
const REST_POLL: Duration = Duration::from_secs(300);
/// A session shorter than this does not reset the backoff (avoids tight reconnect loops).
const STABLE_SESSION: Duration = Duration::from_secs(5);
/// Keep-awake interval while a PC's audio is arriving and we are not sending it our mic.
const PACE_INTERVAL: Duration = Duration::from_millis(20);

/// Hub-wide state shared by all peer tasks.
struct Shared {
    endpoint: Endpoint,
    device_name: String,
    app_version: String,
    max_protocol: u16,
    status: Arc<watch::Sender<HubStatus>>,
    /// Phone-side controls, reported to every PC.
    phone: watch::Sender<PhoneControls>,
    /// Headphone buttons, reported to every v4 PC.
    headset: watch::Sender<HeadsetControls>,
    /// Requests from PCs (peer id, request), for the app to apply.
    requests: mpsc::UnboundedSender<(String, PhoneRequest)>,
    /// Incremented by `network_changed()`; every peer task watches it.
    net_changed: watch::Sender<u64>,
    /// Incremented by `wake()`; every peer task watches it.
    woken: watch::Sender<u64>,
    /// The phone is on a metered (cellular) network: unreachable PCs are given up sooner.
    metered: AtomicBool,
    pc_audio: IncomingStream,
    mic: OutgoingStream,
    slot_busy: Mutex<[bool; SLOTS]>,
    /// Peer ids muted on the phone (see [`Hub::set_muted`]); may name PCs not added yet.
    muted: watch::Sender<Vec<String>>,
    cancel: CancellationToken,
    runtime: tokio::runtime::Handle,
}

/// PC-side state as last reported by the PC.
#[derive(Clone, Copy, Debug)]
struct Remote {
    pc: PcControls,
    extra: PcExtra,
    mic_demand: bool,
}

/// One paired PC.
struct Peer {
    hub: Arc<Shared>,
    slot: usize,
    info: Mutex<PairingInfo>,
    status: StatusCell,
    remote: Mutex<Option<Remote>>,
    /// When this PC last rejected our protocol version.
    old_since: Mutex<Option<Instant>>,
    /// Requests for this PC while connected (written by the session's control loop).
    to_pc: Mutex<Option<mpsc::UnboundedSender<PcRequest>>>,
    mic_stats: Arc<TxStats>,
    /// Notified when this PC's audio stream becomes active (starts uplink pacing).
    audio_started: tokio::sync::Notify,
    /// Keep-awake packets sent.
    pace_sent: std::sync::atomic::AtomicU64,
    cancel: CancellationToken,
}

struct PeerEntry {
    id: String,
    peer: Arc<Peer>,
    task: JoinHandle<()>,
}

/// Phone side: ONE iroh endpoint shared by all peers; one connection task per paired PC.
/// Each peer dials its PC with a growing backoff and rests once its attempts are used up (see
/// `RetrySchedule`); [`Hub::wake`] and [`Hub::network_changed`] start over. When every peer rests
/// ([`HubStatus::dormant`]) the app should shut the hub down: an open endpoint keeps talking to
/// its relay.
pub struct Hub {
    shared: Arc<Shared>,
    peers: Mutex<Vec<PeerEntry>>,
    requests: Mutex<Option<mpsc::UnboundedReceiver<(String, PhoneRequest)>>>,
}

impl Hub {
    pub async fn start(cfg: HubConfig) -> Result<Hub> {
        Self::start_with_options(cfg, NetOptions::default()).await
    }

    pub async fn start_with_options(cfg: HubConfig, opts: NetOptions) -> Result<Hub> {
        let key = net::client_identity(&cfg.data_dir)?;
        let endpoint = net::bind_client(key, &opts).await?;
        let phone = PhoneControls { mic: true, mic_ready: true, volume: None };
        let status = HubStatus {
            mic_enabled: phone.mic_allowed(),
            ..HubStatus::default()
        };
        let (requests_tx, requests) = mpsc::unbounded_channel();
        let shared = Arc::new(Shared {
            endpoint,
            device_name: cfg.device_name,
            app_version: cfg.app_version,
            max_protocol: opts.max_protocol,
            status: Arc::new(watch::channel(status).0),
            phone: watch::channel(phone).0,
            headset: watch::channel(HeadsetControls::default()).0,
            requests: requests_tx,
            net_changed: watch::channel(0).0,
            woken: watch::channel(0).0,
            metered: AtomicBool::new(false),
            pc_audio: IncomingStream::new_mixed(StreamId::PcAudio, SLOTS)?,
            mic: OutgoingStream::new(StreamId::Mic, MIC_BITRATE, MIC_COMPLEXITY)?,
            slot_busy: Mutex::new([false; SLOTS]),
            muted: watch::channel(Vec::new()).0,
            cancel: CancellationToken::new(),
            runtime: tokio::runtime::Handle::current(),
        });
        debug_assert_eq!(shared.pc_audio.len(), SLOTS);
        Ok(Hub {
            shared,
            peers: Mutex::new(Vec::new()),
            requests: Mutex::new(Some(requests)),
        })
    }

    /// Sets the full list of paired PCs (diffed by `peer_id`): new PCs are added, missing ones
    /// dropped, existing connections are left untouched (updated pairing data is used on the
    /// next reconnect). At most [`MAX_PEERS`]; extra entries are ignored.
    pub fn set_peers(&self, peers: Vec<PairingInfo>) {
        let mut wanted: Vec<PairingInfo> = Vec::with_capacity(peers.len());
        for p in peers {
            if wanted.iter().any(|w| w.peer_id() == p.peer_id()) {
                continue;
            }
            if wanted.len() == MAX_PEERS {
                tracing::warn!("more than {MAX_PEERS} PCs paired; ignoring {}", p.pc_name());
                continue;
            }
            wanted.push(p);
        }
        let mut current = self.peers.lock();

        // drop removed peers (their tasks release their audio slot when they finish)
        current.retain(|e| {
            let keep = wanted.iter().any(|w| w.peer_id() == e.id);
            if !keep {
                tracing::info!("removing PC {}", e.id);
                e.peer.cancel.cancel();
            }
            keep
        });

        let mut next = Vec::with_capacity(wanted.len());
        for info in wanted {
            let id = info.peer_id();
            if let Some(pos) = current.iter().position(|e| e.id == id) {
                let entry = current.swap_remove(pos);
                {
                    let mut cur = entry.peer.info.lock();
                    if *cur != info {
                        *cur = info;
                    }
                }
                next.push(entry);
                continue;
            }
            let Some(slot) = self.claim_slot() else {
                tracing::error!("no free audio slot for PC {id}; skipping");
                continue;
            };
            tracing::info!("adding PC {} ({id})", info.pc_name());
            let span = tracing::info_span!("pc", name = %info.pc_name());
            let peer = Arc::new(Peer {
                hub: self.shared.clone(),
                slot,
                status: StatusCell::Peer {
                    hub: self.shared.status.clone(),
                    id: id.as_str().into(),
                },
                info: Mutex::new(info),
                remote: Mutex::new(None),
                old_since: Mutex::new(None),
                to_pc: Mutex::new(None),
                mic_stats: Arc::new(TxStats::default()),
                audio_started: tokio::sync::Notify::new(),
                pace_sent: std::sync::atomic::AtomicU64::new(0),
                cancel: self.shared.cancel.child_token(),
            });
            next.push(PeerEntry {
                id,
                task: self.shared.runtime.spawn(peer.clone().run().instrument(span)),
                peer,
            });
        }
        debug_assert!(current.is_empty());
        *current = next;

        // status entries follow the new list order; existing entries keep their state
        self.shared.status.send_modify(|h| {
            let mut old = std::mem::take(&mut h.peers);
            h.peers = current
                .iter()
                .map(|e| match old.iter().position(|p| p.id == e.id) {
                    Some(i) => old.swap_remove(i),
                    None => PeerStatus {
                        id: e.id.clone(),
                        status: Status {
                            peer_name: Some(e.peer.info.lock().pc_name().to_owned()),
                            ..Status::new()
                        },
                        muted: false,
                        resting: false,
                    },
                })
                .collect();
            h.recompute();
        });
        self.apply_muted(&current);
        for e in current.iter() {
            e.peer.refresh_toggles();
        }
    }

    /// Phone-side mute: the PCs whose peer id is in `ids` stay connected (mic included) but their
    /// audio is left out of the mix, with a short ramp. Replaces the previous set; ids of PCs that
    /// are not paired yet apply once they are added.
    pub fn set_muted(&self, ids: Vec<String>) {
        self.shared.muted.send_replace(ids);
        self.apply_muted(&self.peers.lock());
    }

    /// Pushes the muted set to the peers' mixer slots and status entries. Unmuting restarts the
    /// PC's stream, so the playout never replays audio queued before or during the mute.
    fn apply_muted(&self, current: &[PeerEntry]) {
        let muted = self.shared.muted.borrow();
        for e in current {
            let on = muted.contains(&e.id);
            let rx = e.peer.rx();
            // Under the feeder lock, so no packet sees a half-applied change.
            let mut feeder = rx.feeder.lock();
            let was = rx.shared.muted.swap(on, std::sync::atomic::Ordering::Relaxed);
            if was && !on {
                feeder.reset();
            }
        }
        self.shared.status.send_if_modified(|h| {
            let mut changed = false;
            for p in &mut h.peers {
                let on = muted.contains(&p.id);
                changed |= std::mem::replace(&mut p.muted, on) != on;
            }
            if changed {
                h.recompute();
            }
            changed
        });
    }

    fn claim_slot(&self) -> Option<usize> {
        let mut busy = self.shared.slot_busy.lock();
        let slot = busy.iter().position(|b| !b)?;
        busy[slot] = true;
        let rx = self.shared.pc_audio.slot(slot);
        rx.feeder.lock().reset();
        rx.shared.clear_stats();
        rx.shared.in_use.store(true, std::sync::atomic::Ordering::Release);
        rx.shared.muted.store(false, std::sync::atomic::Ordering::Relaxed);
        Some(slot)
    }

    pub fn status(&self) -> watch::Receiver<HubStatus> {
        self.shared.status.subscribe()
    }

    /// Phone-side controls (apply to all PCs): the mic is sent only if
    /// [`PhoneControls::mic_allowed`]; every PC is told the new values.
    pub fn set_phone_controls(&self, phone: PhoneControls) {
        self.shared.phone.send_if_modified(|v| std::mem::replace(v, phone) != phone);
        let allowed = phone.mic_allowed();
        self.shared.status.send_if_modified(|h| {
            if h.mic_enabled == allowed {
                return false;
            }
            h.mic_enabled = allowed;
            true
        });
        for e in self.peers.lock().iter() {
            e.peer.refresh_toggles();
        }
    }

    /// Headphone-button settings, for the PCs to show. The app acts on them, not the hub.
    pub fn set_headset(&self, headset: HeadsetControls) {
        self.shared.headset.send_if_modified(|v| std::mem::replace(v, headset) != headset);
    }

    /// Endpoint id of this phone: what a PC sees as the id of its peer.
    pub fn id(&self) -> String {
        self.shared.endpoint.id().to_string()
    }

    /// Peak of the played mix since the previous call, `0.0..=1.0`.
    pub fn take_pc_audio_level(&self) -> f32 {
        self.shared.pc_audio.take_level()
    }

    /// Sends a remote-control request to the PC `peer_id`; `false` if it is not connected.
    pub fn request_pc(&self, peer_id: &str, req: PcRequest) -> bool {
        let peers = self.peers.lock();
        let Some(e) = peers.iter().find(|e| e.id == peer_id) else {
            return false;
        };
        let sent = e.peer.to_pc.lock().as_ref().is_some_and(|tx| tx.send(req).is_ok());
        sent
    }

    /// Remote-control requests from PCs with the id of the asking PC. The hub does not apply them;
    /// the app does (and reports the result through [`Hub::set_phone_controls`],
    /// [`Hub::set_muted`] and [`Hub::set_headset`]). `None` after the first call.
    pub fn take_requests(&self) -> Option<mpsc::UnboundedReceiver<(String, PhoneRequest)>> {
        self.requests.lock().take()
    }

    /// Whether the phone's network is metered. Takes effect at the next failed attempt.
    pub fn set_metered(&self, metered: bool) {
        self.shared.metered.store(metered, Ordering::Relaxed);
    }

    /// Something suggests that a PC may be reachable now: PCs waiting for their next attempt are
    /// dialed at once with a fresh budget. Connected PCs and running attempts are not disturbed.
    pub fn wake(&self) {
        self.shared.woken.send_modify(|v| *v = v.wrapping_add(1));
        self.clear_resting();
    }

    /// Peers check for pending signals under the status lock before they rest, so clearing after
    /// the signal was sent leaves no stale flag behind.
    fn clear_resting(&self) {
        self.shared.status.send_if_modified(|h| {
            let resting = h.peers.iter().any(|p| p.resting);
            for p in &mut h.peers {
                p.resting = false;
            }
            resting
        });
    }

    /// Call on connectivity changes: every PC retries immediately and iroh re-probes paths.
    pub fn network_changed(&self) {
        self.shared.net_changed.send_modify(|v| *v = v.wrapping_add(1));
        self.clear_resting();
        let ep = self.shared.endpoint.clone();
        self.shared.runtime.spawn(async move { ep.network_change().await });
    }

    /// Stereo mix of all PCs' audio (can be taken again after the previous one is dropped).
    pub fn pc_audio_playout(&self) -> PlayoutHandle {
        self.shared.pc_audio.take_handle("pc_audio_playout")
    }

    /// Mono mic capture, sent to every PC that demands it (can be taken again after the
    /// previous one is dropped).
    pub fn mic_capture(&self) -> CaptureHandle {
        self.shared.mic.take_handle("mic_capture")
    }

    pub async fn shutdown(self) {
        self.shared.cancel.cancel();
        let tasks: Vec<JoinHandle<()>> = {
            let mut peers = self.peers.lock();
            peers.drain(..).map(|e| e.task).collect()
        };
        for t in tasks {
            let _ = t.await;
        }
        self.shared.endpoint.close().await;
        self.shared.status.send_modify(|h| {
            for p in &mut h.peers {
                clear_connection_status(&mut p.status);
                p.status.state = ConnState::Stopped;
            }
            h.recompute();
        });
    }
}

impl Drop for Hub {
    /// Dropping without [`Hub::shutdown`] still stops all peers and closes the endpoint in the
    /// background.
    fn drop(&mut self) {
        if self.shared.cancel.is_cancelled() {
            return;
        }
        self.shared.cancel.cancel();
        let ep = self.shared.endpoint.clone();
        self.shared.runtime.spawn(async move { ep.close().await });
    }
}

impl Peer {
    fn rx(&self) -> &RxSlot {
        self.hub.pc_audio.slot(self.slot)
    }

    fn refresh_toggles(&self) {
        let allowed = self.hub.phone.borrow().mic_allowed();
        let remote = *self.remote.lock();
        let (pc, extra, mic, demand, connected) = match remote {
            Some(r) => (r.pc, r.extra, allowed && r.pc.mic, r.mic_demand, true),
            None => (PcControls::default(), PcExtra::default(), allowed, false, false),
        };
        self.hub
            .mic
            .tx
            .shared
            .set_enabled(self.slot, connected && mic && demand);
        self.status.update(|s| {
            s.pc_audio_enabled = pc.audio;
            s.mic_enabled = mic;
            s.mic_demanded = demand;
            s.pc = pc;
            s.pc_extra = extra;
        });
    }

    async fn run(self: Arc<Self>) {
        self.reconnect_loop().await;
        // release everything this peer used
        self.hub.mic.tx.shared.set_target(self.slot, None, &self.mic_stats);
        let rx = self.rx();
        rx.shared.in_use.store(false, std::sync::atomic::Ordering::Release);
        rx.feeder.lock().reset();
        self.hub.slot_busy.lock()[self.slot] = false;
    }

    /// Updates this PC's entry in the hub status; `f` returns whether it changed anything.
    fn update_entry(&self, f: impl FnOnce(&mut PeerStatus) -> bool) {
        let StatusCell::Peer { hub, id } = &self.status else { return };
        hub.send_if_modified(|h| h.peers.iter_mut().find(|p| *p.id == **id).is_some_and(f));
    }

    /// Waits until this PC should be dialed again after its attempts were used up.
    async fn rest(&self, net: &mut watch::Receiver<u64>, woken: &mut watch::Receiver<u64>) -> Rested {
        tracing::info!("PC unreachable; waiting for a wake or a network change");
        self.update_entry(|p| {
            // A signal that arrived meanwhile is handled below instead.
            let rest = !net.has_changed().unwrap_or(false) && !woken.has_changed().unwrap_or(false);
            std::mem::replace(&mut p.resting, rest) != rest
        });
        loop {
            tokio::select! {
                _ = net.changed() => return Rested::Woken,
                _ = woken.changed() => return Rested::Woken,
                _ = tokio::time::sleep(REST_POLL) => {
                    let status = self.hub.status.borrow();
                    if status.peers.iter().any(|p| p.status.state == ConnState::Connected) {
                        return Rested::Poll;
                    }
                }
            }
        }
    }

    async fn reconnect_loop(&self) {
        let mut net = self.hub.net_changed.subscribe();
        let mut woken = self.hub.woken.subscribe();
        let mut retry = RetrySchedule::new(Instant::now());
        let mut first = true;
        loop {
            net.borrow_and_update();
            self.status.update(|s| {
                s.state = if first {
                    ConnState::Connecting
                } else {
                    ConnState::Reconnecting
                }
            });
            first = false;
            let attempt = tokio::select! {
                _ = self.cancel.cancelled() => return,
                _ = net.changed() => None,
                r = self.connect_once() => Some(r),
            };
            match attempt {
                None => {
                    tracing::info!("network changed during connect; retrying");
                    retry.reset(Instant::now());
                    continue;
                }
                Some(Ok(session)) => {
                    let started = Instant::now();
                    let conn = session.conn.clone();
                    let reason = self.run_session(session).await;
                    if self.cancel.is_cancelled() {
                        conn.close(VarInt::from_u32(0), b"shutdown");
                        return;
                    }
                    tracing::info!("connection ended: {reason}");
                    self.status.update(|s| s.last_error = Some(reason));
                    if started.elapsed() >= STABLE_SESSION {
                        retry.reset(Instant::now());
                        continue;
                    }
                }
                Some(Err(err)) => {
                    tracing::info!("connect failed: {err:#}");
                    self.status.update(|s| s.last_error = Some(format!("{err:#}")));
                }
            }
            if woken.has_changed().unwrap_or(false) {
                // Woken during the attempt: it may have started before the PC was up.
                woken.borrow_and_update();
                retry.reset(Instant::now());
            }
            let signal = match retry.failed(self.hub.metered.load(Ordering::Relaxed), Instant::now()) {
                Some(delay) => tokio::select! {
                    _ = self.cancel.cancelled() => return,
                    _ = net.changed() => true,
                    _ = woken.changed() => true,
                    _ = tokio::time::sleep(delay) => false,
                },
                None => tokio::select! {
                    _ = self.cancel.cancelled() => return,
                    woken = self.rest(&mut net, &mut woken) => woken == Rested::Woken,
                },
            };
            if signal {
                retry.reset(Instant::now());
            }
        }
    }

    /// Connects with the newest protocol version the PC accepts.
    async fn connect_once(&self) -> Result<Session> {
        let newest = self.hub.max_protocol;
        let known_old = self.old_since.lock().is_some_and(|t| t.elapsed() < OLD_PC_MEMORY);
        if !known_old {
            match self.dial(newest).await? {
                Dialed::Accepted(session) => {
                    *self.old_since.lock() = None;
                    return Ok(session);
                }
                Dialed::OldPc(reason) if newest == MIN_PROTOCOL_VERSION => bail!("rejected by PC: {reason}"),
                Dialed::OldPc(_) => {
                    tracing::info!("PC does not speak v{newest}; falling back to v{MIN_PROTOCOL_VERSION}");
                    *self.old_since.lock() = Some(Instant::now());
                }
            }
        }
        match self.dial(MIN_PROTOCOL_VERSION).await? {
            Dialed::Accepted(session) => Ok(session),
            Dialed::OldPc(reason) => {
                *self.old_since.lock() = None;
                bail!("rejected by PC: {reason}")
            }
        }
    }

    /// Dials the PC and performs the Hello/Welcome handshake of `version`.
    async fn dial(&self, version: u16) -> Result<Dialed> {
        let info = self.info.lock().clone();
        let conn = tokio::time::timeout(
            CONNECT_TIMEOUT,
            self.hub.endpoint.connect(info.endpoint_addr(), ALPN),
        )
        .await
        .context("connect timed out")?
        .context("connect")?;
        let handshake = async {
            let (mut send, mut recv) = conn.open_bi().await?;
            let phone = *self.hub.phone.borrow();
            ControlMsg::Hello {
                version,
                secret: *info.secret(),
                device_name: self.hub.device_name.clone(),
                phone,
            }
            .write_to(&mut send)
            .await?;
            match ControlMsg::read_from(&mut recv, version).await? {
                ControlMsg::Welcome {
                    pc_name,
                    pc,
                    mic_demanded,
                } => {
                    *self.remote.lock() = Some(Remote {
                        pc,
                        extra: PcExtra::default(),
                        mic_demand: mic_demanded,
                    });
                    Ok(Ok((send, recv, pc_name, phone)))
                }
                ControlMsg::Reject { reason } if reason.starts_with(REJECT_VERSION) => Ok(Err(reason)),
                ControlMsg::Reject { reason } => bail!("rejected by PC: {reason}"),
                other => bail!("unexpected handshake reply {other:?}"),
            }
        };
        match tokio::time::timeout(HELLO_TIMEOUT, handshake).await {
            Ok(Ok(Ok((send, recv, pc_name, sent)))) => {
                Ok(Dialed::Accepted(Session { conn, version, send, recv, pc_name, sent }))
            }
            Ok(Ok(Err(reason))) => {
                conn.close(VarInt::from_u32(0), b"protocol version");
                Ok(Dialed::OldPc(reason))
            }
            Ok(Err(err)) => {
                conn.close(VarInt::from_u32(0), b"handshake failed");
                Err(err)
            }
            Err(_) => {
                conn.close(VarInt::from_u32(0), b"handshake timeout");
                bail!("handshake timed out")
            }
        }
    }

    /// Runs one connected session; returns the reason it ended.
    async fn run_session(&self, session: Session) -> String {
        let Session { conn, version, send, recv, pc_name, sent } = session;
        let conn = &conn;
        tracing::info!("connected to '{pc_name}' (v{version})");
        self.rx().feeder.lock().reset();
        self.hub
            .mic
            .tx
            .shared
            .set_target(self.slot, Some(conn.clone()), &self.mic_stats);
        let (to_pc, to_pc_rx) = mpsc::unbounded_channel();
        *self.to_pc.lock() = Some(to_pc);
        // Publish the Welcome demand before Connected: a transient false here
        // would turn a reconnect into a fresh microphone request.
        self.refresh_toggles();
        self.status.update(|s| {
            clear_connection_status(s);
            s.state = ConnState::Connected;
            s.peer_name = Some(pc_name);
            s.peer_info = None;
            s.last_error = None;
        });
        self.update_entry(|p| std::mem::take(&mut p.resting));
        let media = Media {
            tx: &self.mic_stats,
            out_dir: Dir::Mic,
            rx: self.rx(),
            in_stream: StreamId::PcAudio,
            in_dir: Dir::PcAudio,
            activity: Some(&self.audio_started),
            rx_started: Default::default(),
        };
        let reason = tokio::select! {
            _ = self.cancel.cancelled() => "removed".to_owned(),
            e = conn.closed() => format!("connection closed: {e}"),
            r = self.control_loop(version, send, recv, sent, to_pc_rx) => match r {
                Ok(()) => "control stream closed".to_owned(),
                Err(err) => format!("control stream: {err:#}"),
            },
            _ = recv_media(conn, &media, &self.status) => "datagram stream ended".to_owned(),
            _ = stats_loop(conn, &media, &self.status) => "link died while streaming".to_owned(),
            _ = self.pace_loop(conn) => "pacing ended".to_owned(),
        };
        *self.to_pc.lock() = None;
        if let Some(ConnectionError::ApplicationClosed(close)) = conn.close_reason() {
            if close.error_code == VarInt::from_u32(CLOSE_SHUTDOWN) {
                *self.old_since.lock() = None;
            }
        }
        self.hub.mic.tx.shared.set_target(self.slot, None, &self.mic_stats);
        *self.remote.lock() = None;
        conn.close(VarInt::from_u32(0), b"bye");
        self.status.update(|s| {
            clear_connection_status(s);
            s.state = ConnState::Reconnecting;
            s.media = Default::default();
        });
        self.refresh_toggles();
        reason
    }

    /// Keeps this phone's Wi-Fi out of power save while the PC's audio arrives: a tiny datagram
    /// every 20 ms, but only while audio is streaming, is not muted on the phone and the PC is not
    /// already receiving our mic (which is uplink traffic itself). Sleeps (no timer) while there
    /// is no audio.
    async fn pace_loop(&self, conn: &Connection) {
        let mut pkt = [0u8; DATAGRAM_HEADER_LEN];
        DatagramHeader {
            kind: PacketKind::Pace,
            stream: StreamId::PcAudio,
            seq: 0,
        }
        .write(&mut pkt);
        let pkt = bytes::Bytes::copy_from_slice(&pkt);
        loop {
            if !self.rx().feeder.lock().is_streaming(Instant::now()) {
                self.audio_started.notified().await;
                continue;
            }
            let mut tick = tokio::time::interval(PACE_INTERVAL);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tick.tick().await;
                if !self.rx().feeder.lock().is_streaming(Instant::now()) {
                    break;
                }
                if self.mic_stats.active.load(std::sync::atomic::Ordering::Relaxed)
                    || self.rx().shared.muted.load(std::sync::atomic::Ordering::Relaxed)
                {
                    continue;
                }
                if conn.send_datagram(pkt.clone()).is_ok() {
                    self.pace_sent
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
            }
        }
    }

    /// The v4 controls as this PC should see them.
    fn extra(&self) -> PhoneExtra {
        let StatusCell::Peer { id, .. } = &self.status else { return PhoneExtra::default() };
        PhoneExtra {
            muted: self.hub.muted.borrow().iter().any(|m| **m == **id),
            headset: *self.hub.headset.borrow(),
        }
    }

    async fn control_loop(
        &self,
        version: u16,
        mut send: SendStream,
        recv: RecvStream,
        mut sent: PhoneControls,
        mut to_pc: mpsc::UnboundedReceiver<PcRequest>,
    ) -> Result<()> {
        let mut incoming = spawn_control_reader(recv, version);
        let mut muted_rx = self.hub.muted.subscribe();
        let mut headset_rx = self.hub.headset.subscribe();
        let mut sent_extra = self.extra();
        if version >= 4 {
            let info = PeerInfo { os: Os::current(), app_version: self.hub.app_version.clone() };
            ControlMsg::Info(info).write_to(&mut send).await?;
            ControlMsg::PhoneExtra(sent_extra).write_to(&mut send).await?;
        }
        let mut phone_rx = self.hub.phone.subscribe();
        // the controls may have changed between Hello and now
        phone_rx.mark_changed();
        loop {
            tokio::select! {
                msg = incoming.recv() => {
                    let Some(msg) = msg else { return Ok(()) };
                    match msg {
                        ControlMsg::SetPhone(req) => {
                            tracing::info!("PC request: {req:?}");
                            if let StatusCell::Peer { id, .. } = &self.status {
                                let _ = self.hub.requests.send((id.to_string(), req));
                            }
                            continue;
                        }
                        ControlMsg::Info(info) => {
                            self.status.update(|s| s.peer_info = Some(info));
                            continue;
                        }
                        ControlMsg::PcMedia(media) => {
                            tracing::debug!("PC media: {:?} '{}'", media.playback, media.app);
                            self.status.update(|s| s.media = media);
                            continue;
                        }
                        msg => {
                            let mut remote = self.remote.lock();
                            let r = remote.as_mut().context("not connected")?;
                            match msg {
                                ControlMsg::PcState(pc) => r.pc = pc,
                                ControlMsg::PcExtra(extra) => r.extra = extra,
                                ControlMsg::MicDemand(on) => r.mic_demand = on,
                                other => tracing::debug!("unexpected control message {other:?}"),
                            }
                        }
                    }
                    self.refresh_toggles();
                }
                Some(req) = to_pc.recv() => {
                    send_control(&mut send, version, ControlMsg::SetPc(req)).await?;
                }
                r = async { tokio::select! { r = muted_rx.changed() => r, r = headset_rx.changed() => r } },
                    if version >= 4 =>
                {
                    r?;
                    let now = self.extra();
                    if now != sent_extra {
                        ControlMsg::PhoneExtra(now).write_to(&mut send).await?;
                        sent_extra = now;
                    }
                }
                r = phone_rx.changed() => {
                    r?;
                    let now = *phone_rx.borrow_and_update();
                    if now != sent {
                        ControlMsg::PhoneState(now).write_to(&mut send).await?;
                        sent = now;
                    }
                }
            }
        }
    }
}

/// Why a resting PC is dialed again.
#[derive(PartialEq)]
enum Rested {
    /// A wake or a network change: start over with a fresh budget.
    Woken,
    /// Another PC is connected: one attempt, then rest again.
    Poll,
}

enum Dialed {
    Accepted(Session),
    /// The PC does not know the version we named; its reason.
    OldPc(String),
}

/// A handshaken connection to a PC.
struct Session {
    conn: Connection,
    /// Protocol version of this link.
    version: u16,
    send: SendStream,
    recv: RecvStream,
    pc_name: String,
    /// Phone controls carried by the `Hello`.
    sent: PhoneControls,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{Server, ServerConfig};

    /// Pushes 10 ms blocks in real time until `stop`; amplitude 0 makes digital silence.
    fn feed(mut cap: CaptureHandle, amp: f32, stop: Arc<AtomicBool>) -> std::thread::JoinHandle<()> {
        std::thread::spawn(move || {
            let ch = cap.channels();
            let mut buf = vec![0f32; 480 * ch];
            let mut phase = 0f32;
            let start = Instant::now();
            let mut n = 0u64;
            while !stop.load(Ordering::Relaxed) {
                for f in buf.chunks_exact_mut(ch) {
                    f.fill(phase.sin() * amp);
                    phase += 0.05;
                }
                n += 1;
                if let Some(d) = (start + Duration::from_millis(10 * n)).checked_duration_since(Instant::now()) {
                    std::thread::sleep(d);
                }
                cap.push(&buf);
            }
        })
    }

    async fn wait_for(status: &mut watch::Receiver<HubStatus>, cond: impl FnMut(&HubStatus) -> bool) {
        tokio::time::timeout(Duration::from_secs(20), status.wait_for(cond)).await.unwrap().unwrap();
    }

    /// The PC is off: on a metered network the hub gives up quickly, stays quiet, and connects
    /// after a wake once the PC is back.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn rests_while_the_pc_is_off_and_connects_after_a_wake() {
        let (sdir, hdir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let start = |port| {
            let cfg =
                ServerConfig { data_dir: sdir.path().to_path_buf(), pc_name: "PC".into(), app_version: "t".into() };
            Server::start_with_options(cfg, NetOptions { port: Some(port), ..NetOptions::local_only() })
        };
        let server = start(0).await.unwrap();
        let pairing = server.pairing().borrow().clone().unwrap();
        let port: u16 = std::fs::read_to_string(sdir.path().join("server.port")).unwrap().trim().parse().unwrap();
        let hub = Hub::start_with_options(
            HubConfig { data_dir: hdir.path().to_path_buf(), device_name: "Phone".into(), app_version: "t".into() },
            NetOptions::local_only(),
        )
        .await
        .unwrap();
        hub.set_metered(true);
        hub.set_peers(vec![pairing]);
        let mut hs = hub.status();
        wait_for(&mut hs, |h| h.peers[0].status.state == ConnState::Connected).await;
        assert!(!hs.borrow().dormant());

        server.shutdown().await;
        // Dialing a closed port only fails by timeout, so this takes the whole metered window.
        tokio::time::timeout(Duration::from_secs(60), hs.wait_for(HubStatus::dormant)).await.unwrap().unwrap();
        assert_eq!(hs.borrow().peers[0].status.state, ConnState::Reconnecting);

        let server = start(port).await.unwrap();
        tokio::time::sleep(Duration::from_secs(4)).await;
        assert!(hs.borrow().dormant(), "no polling while dormant");

        hub.wake();
        assert!(!hub.status().borrow().dormant());
        wait_for(&mut hs, |h| h.peers[0].status.state == ConnState::Connected).await;

        // A wake does not disturb a connected PC.
        hub.wake();
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(hs.borrow().peers[0].status.state, ConnState::Connected);
        hub.shutdown().await;
        server.shutdown().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn uplink_pacing_only_while_pc_audio_streams() {
        let (sdir, hdir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let server = Server::start_with_options(
            ServerConfig {
                data_dir: sdir.path().to_path_buf(),
                pc_name: "PC".into(),
                app_version: "t".into(),
            },
            NetOptions::local_only(),
        )
        .await
        .unwrap();
        let hub = Hub::start_with_options(
            HubConfig {
                data_dir: hdir.path().to_path_buf(),
                device_name: "Phone".into(),
                app_version: "t".into(),
            },
            NetOptions::local_only(),
        )
        .await
        .unwrap();
        hub.set_peers(vec![server.pairing().borrow().clone().unwrap()]);
        let mut hs = hub.status();
        tokio::time::timeout(
            Duration::from_secs(10),
            hs.wait_for(|h| h.peers.iter().any(|p| p.status.state == ConnState::Connected)),
        )
        .await
        .unwrap()
        .unwrap();
        let peer = hub.peers.lock()[0].peer.clone();
        let sent = || peer.pace_sent.load(Ordering::Relaxed);
        let received = || server.inner.mic.slot(0).shared.pace.load(Ordering::Relaxed);

        // no PC audio: no pacing
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(sent(), 0);

        // PC audio streaming, mic not demanded: ~50 packets per second
        let stop = Arc::new(AtomicBool::new(false));
        let pc = feed(server.pc_audio_capture(), 0.5, stop.clone());
        tokio::time::sleep(Duration::from_millis(1000)).await;
        let (s0, t0) = (sent(), Instant::now());
        tokio::time::sleep(Duration::from_millis(2000)).await;
        let rate = (sent() - s0) as f64 / t0.elapsed().as_secs_f64();
        println!("pacing rate {rate:.1}/s");
        assert!((40.0..=55.0).contains(&rate), "pacing rate {rate}");

        // the PC receives and ignores them: no mic activity or traffic
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(received() >= sent() - 5, "server saw {} of {}", received(), sent());
        let s = server.status().borrow().clone();
        assert!(!s.mic.active && s.mic.kbps == 0.0, "{:?}", s.mic);
        assert_eq!(server.inner.mic.slot(0).shared.bytes.load(Ordering::Relaxed), 0);

        // while our mic is sent to that PC, the mic itself is the uplink traffic: no pacing
        server.set_mic_demand(true);
        let mic_stop = Arc::new(AtomicBool::new(false));
        let mic = feed(hub.mic_capture(), 0.3, mic_stop.clone());
        tokio::time::sleep(Duration::from_millis(500)).await;
        let s1 = sent();
        tokio::time::sleep(Duration::from_millis(1000)).await;
        assert!(sent() - s1 <= 2, "paced while sending the mic: {}", sent() - s1);
        mic_stop.store(true, Ordering::Relaxed);
        mic.join().unwrap();

        // PC audio stops (silence marker): pacing stops right away
        stop.store(true, Ordering::Relaxed);
        pc.join().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let silent = feed(server.pc_audio_capture(), 0.0, stop.clone());
        tokio::time::sleep(Duration::from_millis(800)).await;
        let s2 = sent();
        tokio::time::sleep(Duration::from_millis(1000)).await;
        assert_eq!(sent(), s2, "pacing continued after the audio went silent");
        stop.store(true, Ordering::Relaxed);
        silent.join().unwrap();

        hub.shutdown().await;
        server.shutdown().await;
    }
}
