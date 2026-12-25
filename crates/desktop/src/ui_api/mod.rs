//! The local UI contract over a unix socket (docs/UI-CONTRACT.md): JSON Lines, many clients.
//! One task rebuilds the snapshot when `Shared` says something changed and publishes it if it differs; every
//! client has its own tasks and only ever holds the latest snapshot, so a stuck one costs nothing and is dropped.

mod commands;
pub mod ctl;
mod snapshot;

use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use audiobridge_ui_contract::{parse_request, Event, Fault, Kind, PcAudioState, State, MAX_LINE};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{mpsc, watch};

use crate::paths;
use crate::shared::shared;

const APP: &str = env!("CARGO_PKG_VERSION");
/// Minimum spacing between two snapshots.
const MIN_INTERVAL: Duration = Duration::from_millis(50);
/// A client that takes nothing for this long is dropped.
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);

/// The published snapshot, one JSON line.
type Published = Arc<str>;

/// Starts listening. Only the primary instance may call it: it replaces a stale socket file.
pub fn spawn(rt: &tokio::runtime::Runtime) -> Result<()> {
    let path = paths::ui_socket();
    let dir = path.parent().context("socket directory")?;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .with_context(|| format!("creating {}", dir.display()))?;
    let _ = std::fs::remove_file(&path);
    let _guard = rt.enter();
    let listener = UnixListener::bind(&path).with_context(|| format!("binding {}", path.display()))?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).context("socket permissions")?;
    let changed = shared().ui_changes();
    let first = snapshot::current(0.0);
    let (state, _) = watch::channel(encode(&first));
    let state = Arc::new(state);
    rt.spawn(publish(changed, state.clone(), first));
    rt.spawn(accept(listener, state));
    tracing::info!(component = "ui-api", phase = "listen", socket = %path.display());
    Ok(())
}

pub fn remove_socket() {
    let _ = std::fs::remove_file(paths::ui_socket());
}

fn encode(state: &State) -> Published {
    let mut line = Event::State(Box::new(state.clone())).to_json();
    line.push('\n');
    line.into()
}

/// Republishes after changes; the level is sampled only while something plays and someone watches.
async fn publish(mut changed: watch::Receiver<()>, tx: Arc<watch::Sender<Published>>, mut last: State) {
    loop {
        let metering = last.streams.pc_audio.state == PcAudioState::Playing && tx.receiver_count() > 0;
        tokio::select! {
            r = changed.changed() => if r.is_err() { return },
            () = tokio::time::sleep(MIN_INTERVAL), if metering => {}
        }
        let next = snapshot::current(shared().take_pc_audio_level());
        if next != last {
            tx.send_replace(encode(&next));
            last = next;
        }
        tokio::time::sleep(MIN_INTERVAL).await;
    }
}

async fn accept(listener: UnixListener, state: Arc<watch::Sender<Published>>) {
    let mut next_id = 0u64;
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                next_id += 1;
                tokio::spawn(client(next_id, stream, state.subscribe()));
                // Wakes the publisher, which may have to start metering.
                shared().notify_ui();
            }
            Err(e) => {
                tracing::warn!(component = "ui-api", phase = "accept", reason = %e);
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

async fn client(id: u64, stream: UnixStream, state: watch::Receiver<Published>) {
    tracing::debug!(component = "ui-api", phase = "connected", client = id);
    let (read, write) = stream.into_split();
    let (replies, replies_rx) = mpsc::channel(8);
    let reader = tokio::spawn(read_requests(id, read, replies));
    match write_events(write, state, replies_rx).await {
        Ok(()) => tracing::debug!(component = "ui-api", phase = "closed", client = id),
        Err(e) => tracing::info!(component = "ui-api", phase = "dropped", client = id, reason = %e),
    }
    reader.abort();
}

/// Ends with `Ok` when the client closed its side and every reply is written.
async fn write_events(
    mut write: OwnedWriteHalf,
    mut state: watch::Receiver<Published>,
    mut replies: mpsc::Receiver<Event>,
) -> Result<()> {
    send(&mut write, line(&Event::hello(APP, Kind::Pc)).as_bytes()).await?;
    loop {
        // Cloned out: the guard must not be held across a write.
        let now = state.borrow_and_update().clone();
        send(&mut write, now.as_bytes()).await?;
        loop {
            tokio::select! {
                reply = replies.recv() => match reply {
                    Some(event) => send(&mut write, line(&event).as_bytes()).await?,
                    None => return Ok(()),
                },
                r = state.changed() => {
                    r?;
                    break;
                }
            }
        }
    }
}

fn line(event: &Event) -> String {
    event.to_json() + "\n"
}

async fn send(write: &mut OwnedWriteHalf, bytes: &[u8]) -> Result<()> {
    tokio::time::timeout(WRITE_TIMEOUT, write.write_all(bytes)).await.context("client does not read")??;
    Ok(())
}

async fn read_requests(client: u64, read: OwnedReadHalf, replies: mpsc::Sender<Event>) {
    let mut read = BufReader::new(read);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match (&mut read).take(MAX_LINE as u64 + 1).read_until(b'\n', &mut buf).await {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let too_long = buf.len() > MAX_LINE && buf.last() != Some(&b'\n');
        let text = String::from_utf8_lossy(&buf);
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        let outcome = match parse_request(text) {
            _ if too_long => Err((String::new(), Fault::invalid("request is longer than 64 KiB"))),
            Ok(request) => Ok(commands::execute(client, request)),
            Err(fault) => Err(fault),
        };
        let (event, quit) = match outcome {
            Ok(done) => (done.event, done.quit),
            Err((re, fault)) => {
                tracing::info!(component = "ui-api", phase = "refused", client, reason = %fault.message);
                (Event::reply(re, Err(fault)), false)
            }
        };
        if replies.send(event).await.is_err() || too_long {
            return;
        }
        if quit {
            // Lets the reply leave before the runtime goes away.
            tokio::time::sleep(MIN_INTERVAL).await;
            shared().request_exit();
        }
    }
}
