//! Linux end of the pipe: JSON Lines over the service's unix socket `$XDG_RUNTIME_DIR/audiobridge/ui.sock`.
//! One thread per `open`: connect → up → lines → down → pause → connect.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tauri::{ipc::Channel, Builder, Wry};

use crate::{launch_linux, window_linux, LinkEvent};

const RETRY_DELAY: Duration = Duration::from_secs(1);
/// The service reads at once; a longer wait means it hangs, and the window must not hang with it.
const WRITE_TIMEOUT: Duration = Duration::from_secs(1);
/// Of docs/UI-CONTRACT.md, the line feed not counted.
const MAX_LINE: usize = 64 * 1024;

#[derive(Default)]
pub struct Link(Arc<Mutex<Shared>>);

#[derive(Default)]
struct Shared {
    /// Counts `open` calls: the thread of an earlier page stops when it sees a newer number.
    generation: u64,
    /// The writing half, present only while connected.
    stream: Option<UnixStream>,
}

impl Link {
    /// A reloaded page opens the link again and replaces the previous one.
    pub fn open(&self, events: Channel<LinkEvent>) -> Result<(), String> {
        let path = socket_path()?;
        let generation = {
            let mut shared = lock(&self.0);
            shared.generation += 1;
            disconnect(&mut shared);
            shared.generation
        };
        let reader = Reader { path, generation, shared: self.0.clone(), events, logged: None };
        std::thread::Builder::new()
            .name("socket-link".into())
            .spawn(move || reader.run())
            .map(drop)
            .map_err(|e| format!("cannot start the link thread: {e}"))
    }

    pub fn send(&self, mut json: String) -> Result<(), String> {
        if json.len() > MAX_LINE {
            return Err(format!("the request is longer than {MAX_LINE} bytes"));
        }
        json.push('\n');
        let mut shared = lock(&self.0);
        let Some(stream) = shared.stream.as_mut() else {
            return Err("the service is not connected".into());
        };
        stream.write_all(json.as_bytes()).map_err(|e| {
            // Part of the line may be out: only a new connection starts at a line boundary again.
            disconnect(&mut shared);
            format!("the request was not sent: {e}")
        })
    }
}

fn socket_path() -> Result<PathBuf, String> {
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(dir) if !dir.is_empty() => Ok(PathBuf::from(dir).join("audiobridge/ui.sock")),
        _ => Err("XDG_RUNTIME_DIR is not set".into()),
    }
}

/// `Shared` is consistent at every step, so a panic elsewhere does not spoil it.
fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Also wakes the reading thread.
fn disconnect(shared: &mut Shared) {
    if let Some(stream) = shared.stream.take() {
        let _ = stream.shutdown(std::net::Shutdown::Both); // already closed by the other side
    }
}

struct Reader {
    path: PathBuf,
    generation: u64,
    shared: Arc<Mutex<Shared>>,
    events: Channel<LinkEvent>,
    /// The last failure, to log a repeating one only once.
    logged: Option<String>,
}

impl Reader {
    fn run(mut self) {
        // The page starts without knowing whether the service is there: the first failure is told, repeats are not.
        let mut told_down = false;
        loop {
            match self.connect() {
                Ok(Some(stream)) => {
                    self.logged = None;
                    self.emit(LinkEvent::Up);
                    told_down = false;
                    if let Err(e) = self.read_lines(stream) {
                        self.log("read", &e);
                    }
                }
                Ok(None) => return,
                Err(e) => self.log("connect", &e),
            }
            {
                let mut shared = lock(&self.shared);
                if shared.generation != self.generation {
                    return;
                }
                disconnect(&mut shared);
            }
            if !told_down {
                self.emit(LinkEvent::Down);
                told_down = true;
            }
            std::thread::sleep(RETRY_DELAY);
        }
    }

    /// `None`: a newer page has taken over.
    fn connect(&self) -> io::Result<Option<UnixStream>> {
        let stream = UnixStream::connect(&self.path)?;
        let writer = stream.try_clone()?;
        writer.set_write_timeout(Some(WRITE_TIMEOUT))?;
        let mut shared = lock(&self.shared);
        if shared.generation != self.generation {
            return Ok(None);
        }
        shared.stream = Some(writer);
        Ok(Some(stream))
    }

    /// Until the service closes the connection.
    fn read_lines(&self, stream: UnixStream) -> io::Result<()> {
        let mut input = BufReader::new(stream);
        loop {
            let mut line = String::new();
            let read = input.by_ref().take(MAX_LINE as u64 + 1).read_line(&mut line)?;
            if !line.ends_with('\n') {
                if read > MAX_LINE {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "a line is longer than 64 KiB"));
                }
                return Ok(());
            }
            line.pop();
            if !line.is_empty() {
                self.emit(LinkEvent::Line { line });
            }
        }
    }

    fn emit(&self, event: LinkEvent) {
        if let Err(e) = self.events.send(event) {
            eprintln!("level=warn component=socket-link phase=emit reason=\"{e}\"");
        }
    }

    fn log(&mut self, phase: &str, error: &io::Error) {
        let failure = format!("component=socket-link phase={phase} reason=\"{error}\"");
        if self.logged.as_ref() != Some(&failure) {
            eprintln!("level=warn {failure}");
            self.logged = Some(failure);
        }
    }
}

/// Ends the process on a wrong command line and when a running window has taken this launch over.
pub fn configure(builder: Builder<Wry>) -> Builder<Wry> {
    let options = launch_linux::parse(std::env::args_os().skip(1)).unwrap_or_else(|e| {
        eprintln!("audiobridge-ui: {e}\n{}", launch_linux::USAGE);
        std::process::exit(2);
    });
    window_linux::configure(builder, &options).manage(options).manage(Link::default())
}
