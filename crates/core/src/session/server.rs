//! PC side: accepts one active phone, streams PC audio, receives the phone mic.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Result};
use parking_lot::Mutex;
use iroh::endpoint::{Connection, RecvStream, SendStream, VarInt};
use iroh::{Endpoint, Watcher};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use super::{
    clear_connection_status, net, recv_media, secret_eq, send_control, spawn_control_reader, stats_loop, ConnState,
    Dir, Media, NetOptions, ServerConfig, Status, StatusCell, CLOSE_SHUTDOWN,
};
use crate::audio::tx::TxStats;
use crate::audio::{CaptureHandle, IncomingStream, OutgoingStream, PlayoutHandle};
use crate::pairing::PairingInfo;
use crate::proto::{
    ControlMsg, Os, PcControls, PcExtra, PcMedia, PcRequest, PeerInfo, PhoneControls, PhoneExtra, PhoneRequest,
    StreamId, Volume, MIN_PROTOCOL_VERSION, REJECT_VERSION,
};

const PC_AUDIO_BITRATE: i32 = 192_000;
const PC_AUDIO_COMPLEXITY: i32 = 9;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const ADDR_REFRESH: Duration = Duration::from_secs(30);
const CLOSE_REPLACED: u32 = 1;
const CLOSE_REJECTED: u32 = 2;
/// The server sends PC audio to exactly one phone.
const PHONE: usize = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Toggles {
    pc: PcControls,
    extra: PcExtra,
    mic_demand: bool,
}

/// What the connected phone told about itself.
#[derive(Clone, Debug)]
struct PhoneSide {
    id: String,
    controls: PhoneControls,
    /// `None` for a v3 phone.
    extra: Option<PhoneExtra>,
    info: Option<PeerInfo>,
}

struct ActiveConn {
    id: u64,
    conn: Connection,
    cancel: CancellationToken,
    /// Requests for this phone, written by its control loop.
    to_phone: mpsc::UnboundedSender<PhoneRequest>,
}

pub(super) struct Inner {
    endpoint: Endpoint,
    secret: [u8; 16],
    pc_name: String,
    app_version: String,
    max_protocol: u16,
    status_tx: Arc<watch::Sender<Status>>,
    status: StatusCell,
    toggles: watch::Sender<Toggles>,
    /// The PC's current media session (reported to the phone).
    media: watch::Sender<PcMedia>,
    /// The connected phone (`None` without one).
    phone: Mutex<Option<PhoneSide>>,
    /// Requests from the phone, for the app to apply.
    requests: mpsc::UnboundedSender<PcRequest>,
    pc_audio: OutgoingStream,
    pc_audio_stats: Arc<TxStats>,
    pub(super) mic: IncomingStream,
    active: Mutex<Option<ActiveConn>>,
    next_id: AtomicU64,
    cancel: CancellationToken,
}

/// PC side. Persists an iroh secret key + pairing secret in `data_dir` (so the QR stays stable).
pub struct Server {
    pub(super) inner: Arc<Inner>,
    pairing: watch::Receiver<Option<PairingInfo>>,
    requests: Mutex<Option<mpsc::UnboundedReceiver<PcRequest>>>,
    tasks: Vec<JoinHandle<()>>,
}

impl Server {
    pub async fn start(cfg: ServerConfig) -> Result<Server> {
        Self::start_with_options(cfg, NetOptions::default()).await
    }

    pub async fn start_with_options(cfg: ServerConfig, opts: NetOptions) -> Result<Server> {
        let (key, secret) = net::server_identity(&cfg.data_dir)?;
        let endpoint = net::bind_server(&cfg.data_dir, key, &opts).await?;
        let status_tx = Arc::new(watch::channel(Status::new()).0);
        let status = StatusCell::Single(status_tx.clone());
        let toggles = Toggles {
            pc: PcControls::default(),
            extra: PcExtra::default(),
            mic_demand: false,
        };
        let (requests_tx, requests) = mpsc::unbounded_channel();
        let inner = Arc::new(Inner {
            endpoint,
            secret,
            pc_name: cfg.pc_name,
            app_version: cfg.app_version,
            max_protocol: opts.max_protocol,
            status_tx,
            status,
            toggles: watch::channel(toggles).0,
            media: watch::channel(PcMedia::default()).0,
            phone: Mutex::new(None),
            requests: requests_tx,
            pc_audio: OutgoingStream::new(StreamId::PcAudio, PC_AUDIO_BITRATE, PC_AUDIO_COMPLEXITY)?,
            pc_audio_stats: Arc::new(TxStats::default()),
            mic: IncomingStream::new(StreamId::Mic)?,
            active: Mutex::new(None),
            next_id: AtomicU64::new(1),
            cancel: CancellationToken::new(),
        });
        inner.refresh_status_toggles();
        inner.status.update(|s| s.state = ConnState::WaitingForPeer);

        let (pairing_tx, pairing) = watch::channel(Some(inner.make_pairing(&opts)));
        tracing::info!(
            "server {} listening on {:?}",
            inner.endpoint.id(),
            inner.endpoint.bound_sockets()
        );
        let tasks = vec![
            tokio::spawn(inner.clone().accept_loop()),
            tokio::spawn(inner.clone().pairing_loop(pairing_tx, opts)),
        ];
        Ok(Server {
            inner,
            pairing,
            requests: Mutex::new(Some(requests)),
            tasks,
        })
    }

    /// Pairing info for the QR code; updates when addresses change.
    pub fn pairing(&self) -> watch::Receiver<Option<PairingInfo>> {
        self.pairing.clone()
    }

    pub fn status(&self) -> watch::Receiver<Status> {
        self.inner.status_tx.subscribe()
    }

    pub fn set_pc_audio_enabled(&self, on: bool) {
        self.inner.set_toggles(|t| t.pc.audio = on);
    }

    pub fn set_mic_enabled(&self, on: bool) {
        self.inner.set_toggles(|t| t.pc.mic = on);
    }

    /// Whether a PC application is capturing the virtual microphone.
    pub fn set_mic_demand(&self, demanded: bool) {
        self.inner.set_toggles(|t| t.mic_demand = demanded);
    }

    /// Whether the virtual mic is the default recording device (reported to the phone).
    pub fn set_mic_default(&self, on: bool) {
        self.inner.set_toggles(|t| t.pc.mic_default = on);
    }

    /// Default playback device volume (reported to the phone); `None` while unknown.
    pub fn set_volume(&self, volume: Option<Volume>) {
        self.inner.set_toggles(|t| t.pc.volume = volume);
    }

    /// The v4 controls (reported to a v4 phone).
    pub fn set_extra(&self, extra: PcExtra) {
        self.inner.set_toggles(|t| t.extra = extra);
    }

    /// Peak of the sound sent to the phone since the previous call, `0.0..=1.0`.
    pub fn take_pc_audio_level(&self) -> f32 {
        self.inner.pc_audio.tx.shared.level.take()
    }

    /// The PC's current media session (reported to the phone; only changes are sent).
    pub fn set_media(&self, media: PcMedia) {
        let changed = self.inner.media.send_if_modified(|m| {
            if *m == media {
                return false;
            }
            *m = media.clone();
            true
        });
        if changed {
            self.inner.status.update(|s| s.media = media);
        }
    }

    /// Remote-control requests from the phone. The server does not apply them; the app does
    /// (and reports the result through the setters above). Returns `None` after the first call.
    pub fn take_requests(&self) -> Option<mpsc::UnboundedReceiver<PcRequest>> {
        self.requests.lock().take()
    }

    /// Sends a remote-control request to the connected phone; `false` without a phone.
    pub fn request_phone(&self, req: PhoneRequest) -> bool {
        match self.inner.active.lock().as_ref() {
            Some(a) => a.to_phone.send(req).is_ok(),
            None => false,
        }
    }

    /// Stereo PC-audio capture handle (can be taken again after the previous one is dropped).
    pub fn pc_audio_capture(&self) -> CaptureHandle {
        self.inner.pc_audio.take_handle("pc_audio_capture")
    }

    /// Mono mic playout handle (can be taken again after the previous one is dropped).
    pub fn mic_playout(&self) -> PlayoutHandle {
        self.inner.mic.take_handle("mic_playout")
    }

    pub async fn shutdown(mut self) {
        let inner = self.inner.clone();
        inner.stop();
        for t in std::mem::take(&mut self.tasks) {
            let _ = t.await;
        }
        inner.endpoint.close().await;
        inner.status.update(|s| {
            clear_connection_status(s);
            s.peer_name = None;
            s.peer_id = None;
            s.peer_info = None;
            s.state = ConnState::Stopped;
        });
    }
}

impl Drop for Server {
    /// Dropping without [`Server::shutdown`] still stops all tasks and closes the endpoint
    /// in the background.
    fn drop(&mut self) {
        if self.inner.cancel.is_cancelled() {
            return;
        }
        self.inner.stop();
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            let ep = self.inner.endpoint.clone();
            rt.spawn(async move { ep.close().await });
        }
    }
}

impl Inner {
    /// Cancels all tasks and disconnects the phone.
    fn stop(&self) {
        self.cancel.cancel();
        if let Some(active) = self.active.lock().take() {
            active.cancel.cancel();
            active.conn.close(VarInt::from_u32(CLOSE_SHUTDOWN), b"shutdown");
        }
        self.pc_audio.tx.shared.set_target(PHONE, None, &self.pc_audio_stats);
    }

    fn make_pairing(&self, opts: &NetOptions) -> PairingInfo {
        let addrs = net::gather_addrs(&self.endpoint, opts.include_loopback);
        let relay = self.endpoint.addr().relay_urls().next().cloned();
        PairingInfo::new(self.endpoint.id(), self.secret, &self.pc_name, addrs, relay)
    }

    async fn pairing_loop(self: Arc<Self>, tx: watch::Sender<Option<PairingInfo>>, opts: NetOptions) {
        let mut watcher = self.endpoint.watch_addr();
        loop {
            tokio::select! {
                _ = self.cancel.cancelled() => return,
                r = watcher.updated() => if r.is_err() { return },
                _ = tokio::time::sleep(ADDR_REFRESH) => {}
            }
            let info = self.make_pairing(&opts);
            tx.send_if_modified(|cur| {
                if cur.as_ref() == Some(&info) {
                    false
                } else {
                    tracing::info!("pairing addresses: {:?} relay {:?}", info.addrs(), info.relay_url());
                    *cur = Some(info);
                    true
                }
            });
        }
    }

    fn set_toggles(&self, f: impl FnOnce(&mut Toggles)) {
        self.toggles.send_if_modified(|t| {
            let before = *t;
            f(t);
            *t != before
        });
        self.refresh_status_toggles();
    }

    fn refresh_status_toggles(&self) {
        let t = *self.toggles.borrow();
        let connected = self.active.lock().is_some();
        let phone = if connected { self.phone.lock().clone() } else { None };
        let phone_ok = phone.as_ref().is_none_or(|p| p.controls.mic_allowed());
        self.pc_audio.tx.shared.set_enabled(PHONE, connected && t.pc.audio);
        self.status.update(|s| {
            s.pc_audio_enabled = t.pc.audio;
            s.mic_enabled = t.pc.mic && phone_ok;
            s.mic_demanded = t.mic_demand;
            s.pc = t.pc;
            s.pc_extra = t.extra;
            s.phone = phone.as_ref().map(|p| p.controls);
            s.phone_extra = phone.as_ref().and_then(|p| p.extra);
            (s.peer_id, s.peer_info) = phone.map_or((None, None), |p| (Some(p.id), p.info));
        });
    }

    /// Records a report of connection `id`, unless it was replaced meanwhile.
    fn update_phone(&self, id: u64, f: impl FnOnce(&mut PhoneSide)) {
        {
            let active = self.active.lock();
            if active.as_ref().is_some_and(|a| a.id == id) {
                if let Some(phone) = self.phone.lock().as_mut() {
                    f(phone);
                    tracing::debug!("phone: {phone:?}");
                }
            }
        }
        self.refresh_status_toggles();
    }

    async fn accept_loop(self: Arc<Self>) {
        loop {
            let incoming = tokio::select! {
                _ = self.cancel.cancelled() => return,
                inc = self.endpoint.accept() => match inc {
                    Some(inc) => inc,
                    None => return,
                },
            };
            let this = self.clone();
            tokio::spawn(async move {
                let conn = match incoming.accept() {
                    Ok(accepting) => match accepting.await {
                        Ok(conn) => conn,
                        Err(err) => {
                            tracing::debug!("handshake failed: {err:#}");
                            return;
                        }
                    },
                    Err(err) => {
                        tracing::debug!("incoming failed: {err:#}");
                        return;
                    }
                };
                match tokio::time::timeout(HANDSHAKE_TIMEOUT, this.authenticate(&conn)).await {
                    Ok(Ok(Some(hs))) => this.install(conn, hs),
                    Ok(Ok(None)) => {}
                    Ok(Err(err)) => tracing::info!("phone handshake failed: {err:#}"),
                    Err(_) => tracing::info!("phone handshake timed out"),
                }
            });
        }
    }

    /// Reads `Hello`; answers `Welcome` or `Reject`. `None` means rejected.
    async fn authenticate(&self, conn: &Connection) -> Result<Option<Handshake>> {
        let (mut send, mut recv) = conn.accept_bi().await?;
        let ControlMsg::Hello {
            version,
            secret,
            device_name,
            phone,
        } = ControlMsg::read_from(&mut recv, self.max_protocol).await?
        else {
            bail!("expected Hello");
        };
        let reason = if !(MIN_PROTOCOL_VERSION..=self.max_protocol).contains(&version) {
            Some(format!(
                "{REJECT_VERSION} {version} (PC: {}); update AudioBridge on both devices",
                self.max_protocol
            ))
        } else if !secret_eq(&secret, &self.secret) {
            Some("invalid pairing secret".to_owned())
        } else {
            None
        };
        if let Some(reason) = reason {
            tracing::warn!("rejecting {device_name} ({}): {reason}", conn.remote_id());
            ControlMsg::Reject { reason }.write_to(&mut send).await?;
            let _ = send.finish();
            // let the phone read the reason and close; then close from our side
            let _ = tokio::time::timeout(Duration::from_secs(2), conn.closed()).await;
            conn.close(VarInt::from_u32(CLOSE_REJECTED), b"rejected");
            return Ok(None);
        }
        let sent = *self.toggles.borrow();
        ControlMsg::Welcome {
            pc_name: self.pc_name.clone(),
            pc: sent.pc,
            mic_demanded: sent.mic_demand,
        }
        .write_to(&mut send)
        .await?;
        Ok(Some(Handshake { name: device_name, version, phone, sent, send, recv }))
    }

    /// Makes `conn` the active phone connection, replacing any previous one.
    fn install(self: &Arc<Self>, conn: Connection, hs: Handshake) {
        if self.cancel.is_cancelled() {
            conn.close(VarInt::from_u32(CLOSE_SHUTDOWN), b"shutdown");
            return;
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let cancel = self.cancel.child_token();
        let (to_phone, to_phone_rx) = mpsc::unbounded_channel();
        {
            let mut active = self.active.lock();
            if let Some(old) = active.take() {
                tracing::info!("replacing previous phone connection");
                old.cancel.cancel();
                old.conn.close(VarInt::from_u32(CLOSE_REPLACED), b"replaced");
            }
            *active = Some(ActiveConn {
                id,
                conn: conn.clone(),
                cancel: cancel.clone(),
                to_phone,
            });
            let id = conn.remote_id().to_string();
            *self.phone.lock() = Some(PhoneSide { id, controls: hs.phone, extra: None, info: None });
        }
        tracing::info!("phone '{}' connected ({}, v{}): {:?}", hs.name, conn.remote_id(), hs.version, hs.phone);
        self.mic.slot(0).feeder.lock().reset();
        self.pc_audio
            .tx
            .shared
            .set_target(PHONE, Some(conn.clone()), &self.pc_audio_stats);
        self.status.update(|s| {
            clear_connection_status(s);
            s.state = ConnState::Connected;
            s.peer_name = Some(hs.name);
            s.last_error = None;
        });
        self.refresh_status_toggles();
        let this = self.clone();
        let session =
            Session { id, version: hs.version, sent: hs.sent, send: hs.send, recv: hs.recv, to_phone: to_phone_rx };
        tokio::spawn(async move {
            this.run_connection(&conn, session, &cancel).await;
            let still_active = {
                let mut active = this.active.lock();
                if active.as_ref().is_some_and(|a| a.id == id) {
                    *active = None;
                    *this.phone.lock() = None;
                    true
                } else {
                    false
                }
            };
            if still_active {
                tracing::info!("phone disconnected: {:?}", conn.close_reason());
                this.pc_audio.tx.shared.set_target(PHONE, None, &this.pc_audio_stats);
                this.status.update(|s| {
                    clear_connection_status(s);
                    s.peer_name = None;
                    if s.state == ConnState::Connected {
                        s.state = ConnState::WaitingForPeer;
                    }
                });
                this.refresh_status_toggles();
            }
            conn.close(VarInt::from_u32(0), b"bye");
        });
    }

    async fn run_connection(&self, conn: &Connection, session: Session, cancel: &CancellationToken) {
        let media = Media {
            tx: &self.pc_audio_stats,
            out_dir: Dir::PcAudio,
            rx: self.mic.slot(0),
            in_stream: StreamId::Mic,
            in_dir: Dir::Mic,
            activity: None,
            rx_started: Default::default(),
        };
        tokio::select! {
            _ = cancel.cancelled() => {}
            _ = conn.closed() => {}
            r = self.control_loop(session) => {
                if let Err(err) = r {
                    tracing::debug!("control stream ended: {err:#}");
                }
            }
            _ = recv_media(conn, &media, &self.status) => {}
            _ = stats_loop(conn, &media, &self.status) => {}
        }
    }

    async fn control_loop(&self, session: Session) -> Result<()> {
        let Session { id, version, mut sent, mut send, recv, mut to_phone } = session;
        let mut incoming = spawn_control_reader(recv, version);
        if version >= 4 {
            let info = PeerInfo { os: Os::current(), app_version: self.app_version.clone() };
            ControlMsg::Info(info).write_to(&mut send).await?;
            ControlMsg::PcExtra(sent.extra).write_to(&mut send).await?;
        }
        let mut toggles_rx = self.toggles.subscribe();
        // the toggles may have changed between Welcome and now
        toggles_rx.mark_changed();
        // the Welcome carries no media state: send it right away unless there is none
        let mut media_rx = self.media.subscribe();
        media_rx.mark_changed();
        let mut sent_media = PcMedia::default();
        loop {
            tokio::select! {
                msg = incoming.recv() => match msg {
                    None => return Ok(()),
                    Some(ControlMsg::PhoneState(phone)) => self.update_phone(id, |p| p.controls = phone),
                    Some(ControlMsg::PhoneExtra(extra)) => self.update_phone(id, |p| p.extra = Some(extra)),
                    Some(ControlMsg::Info(info)) => self.update_phone(id, |p| p.info = Some(info)),
                    Some(ControlMsg::SetPc(req)) => {
                        tracing::info!("phone request: {req:?}");
                        let _ = self.requests.send(req);
                    }
                    Some(other) => tracing::debug!("unexpected control message {other:?}"),
                },
                Some(req) = to_phone.recv() => {
                    send_control(&mut send, version, ControlMsg::SetPhone(req)).await?;
                }
                r = toggles_rx.changed() => {
                    r?;
                    let t = *toggles_rx.borrow_and_update();
                    if t.pc != sent.pc {
                        ControlMsg::PcState(t.pc).write_to(&mut send).await?;
                    }
                    if t.extra != sent.extra && version >= 4 {
                        ControlMsg::PcExtra(t.extra).write_to(&mut send).await?;
                    }
                    if t.mic_demand != sent.mic_demand {
                        ControlMsg::MicDemand(t.mic_demand).write_to(&mut send).await?;
                    }
                    sent = t;
                }
                r = media_rx.changed() => {
                    r?;
                    let now = media_rx.borrow_and_update().clone();
                    if now != sent_media {
                        ControlMsg::PcMedia(now.clone()).write_to(&mut send).await?;
                        sent_media = now;
                    }
                }
            }
        }
    }
}

/// Result of an accepted `Hello`.
struct Handshake {
    name: String,
    /// Protocol version of this link: the one the phone named.
    version: u16,
    phone: PhoneControls,
    /// Toggles carried by the `Welcome`.
    sent: Toggles,
    send: SendStream,
    recv: RecvStream,
}

/// What the control loop of one connection owns.
struct Session {
    id: u64,
    version: u16,
    sent: Toggles,
    send: SendStream,
    recv: RecvStream,
    to_phone: mpsc::UnboundedReceiver<PhoneRequest>,
}
