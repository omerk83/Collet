//! The window's end: a thread that accepts connections and carries each request to the
//! window's interface thread, which answers it between frames.

use std::io;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc;
use std::thread::JoinHandle;

use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::oneshot;

use super::endpoint::{Endpoint, endpoint};
use super::protocol::{self, Message};

/// Something that happened on the endpoint, for the window to handle.
#[derive(Debug)]
pub enum Event {
    /// A client connected; its connection number.
    Connected(u64),
    /// A request on a connection, waiting for its reply.
    Request(Request),
    /// The client of a connection went away.
    Disconnected(u64),
}

/// A request waiting for the window's reply.
#[derive(Debug)]
pub struct Request {
    /// The connection it came on.
    pub connection: u64,
    /// What it asks.
    pub message: Message,
    reply: oneshot::Sender<Value>,
}

impl Request {
    /// Sends the reply. A client that has gone meanwhile does not get it, which is fine.
    pub fn reply(self, value: Value) {
        let _ = self.reply.send(value);
    }
}

type Wake = Arc<dyn Fn() + Send + Sync>;

/// Serves one project's endpoint until dropped.
pub struct Listener {
    events: mpsc::Receiver<Event>,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
    endpoint: Endpoint,
}

impl Listener {
    /// Starts serving the project in `folder`. `wake` is called (from another thread)
    /// whenever an event is waiting, so that the window draws a frame and handles it.
    ///
    /// The caller must hold the folder's lock ([`collet_app_core::ProjectLock`]): an old
    /// socket left by a window that crashed is then known to be dead and is replaced.
    pub fn start(folder: &Path, wake: impl Fn() + Send + Sync + 'static) -> io::Result<Self> {
        let endpoint = endpoint(folder);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .build()?;
        let accept = {
            let _entered = runtime.enter();
            bind(&endpoint)?
        };
        let (events, receiver) = mpsc::channel();
        let (stop, stopped) = oneshot::channel();
        let wake: Wake = Arc::new(wake);
        let thread = std::thread::Builder::new()
            .name("collet live endpoint".into())
            .spawn(move || {
                runtime.block_on(async move {
                    tokio::select! {
                        () = accept.run(events, wake) => {}
                        _ = stopped => {}
                    }
                });
                // Dropping the runtime drops every connection.
            })?;
        Ok(Self {
            events: receiver,
            stop: Some(stop),
            thread: Some(thread),
            endpoint,
        })
    }

    /// Where it serves.
    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    /// The next waiting event, without waiting.
    pub fn try_next(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        #[cfg(unix)]
        let _ = std::fs::remove_file(&self.endpoint.path);
    }
}

/// Reads requests on one connection and writes the window's replies, until either side
/// ends it.
async fn connection<S>(stream: S, id: u64, events: mpsc::Sender<Event>, wake: Wake)
where
    S: AsyncRead + AsyncWrite,
{
    let send = |event| {
        let sent = events.send(event).is_ok();
        wake();
        sent
    };
    if !send(Event::Connected(id)) {
        return;
    }
    let (read, mut write) = tokio::io::split(stream);
    let mut lines = BufReader::new(read).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(value) => {
                let (reply, answer) = oneshot::channel();
                let request = Request {
                    connection: id,
                    message: Message::parse(&value),
                    reply,
                };
                if !send(Event::Request(request)) {
                    break;
                }
                match answer.await {
                    Ok(reply) => reply,
                    // The window is going away.
                    Err(_) => break,
                }
            }
            Err(e) => protocol::error_reply(&format!("not JSON: {e}")),
        };
        let mut out = reply.to_string();
        out.push('\n');
        if write.write_all(out.as_bytes()).await.is_err() || write.flush().await.is_err() {
            break;
        }
    }
    send(Event::Disconnected(id));
}

#[cfg(unix)]
mod platform {
    use std::io;
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

    use tokio::net::UnixListener;

    use super::{Endpoint, Wake, connection, mpsc};
    use crate::live::Event;

    pub(super) struct Accept(UnixListener);

    /// Makes the private directory, replaces a dead socket and listens.
    pub(super) fn bind(endpoint: &Endpoint) -> io::Result<Accept> {
        let dir = crate::live::endpoint::socket_dir();
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)?;
        let mode = std::fs::metadata(&dir)?.permissions().mode();
        if mode & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!(
                    "{} can be entered by other users (mode {:o}); not serving there",
                    dir.display(),
                    mode & 0o777
                ),
            ));
        }
        // The caller holds the project's lock, so a socket already there belongs to a
        // window that has ended.
        match std::fs::remove_file(&endpoint.path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let listener = UnixListener::bind(&endpoint.path)?;
        std::fs::set_permissions(&endpoint.path, std::fs::Permissions::from_mode(0o600))?;
        Ok(Accept(listener))
    }

    impl Accept {
        pub(super) async fn run(self, events: mpsc::Sender<Event>, wake: Wake) {
            let mut next = 0;
            while let Ok((stream, _)) = self.0.accept().await {
                next += 1;
                tokio::spawn(connection(stream, next, events.clone(), wake.clone()));
            }
        }
    }
}

#[cfg(windows)]
mod platform {
    use std::io;

    use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};

    use super::{Endpoint, Wake, connection, mpsc};
    use crate::live::Event;

    pub(super) struct Accept {
        name: std::path::PathBuf,
        next: NamedPipeServer,
    }

    fn create(name: &std::path::Path, first: bool) -> io::Result<NamedPipeServer> {
        // The default security of a pipe gives full access to its owner, the system and
        // administrators, and lets others only read, which is useless here: a reply only
        // follows a request written on the same handle.
        ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create(name)
    }

    /// Makes the first instance of the pipe. It fails if another program made a pipe of
    /// that name first, so nobody can sit on the name and read the requests.
    pub(super) fn bind(endpoint: &Endpoint) -> io::Result<Accept> {
        Ok(Accept {
            next: create(&endpoint.path, true)?,
            name: endpoint.path.clone(),
        })
    }

    impl Accept {
        pub(super) async fn run(mut self, events: mpsc::Sender<Event>, wake: Wake) {
            let mut count = 0;
            loop {
                if self.next.connect().await.is_err() {
                    return;
                }
                // A new instance waits for the next client before this one is handed on.
                let Ok(next) = create(&self.name, false) else {
                    return;
                };
                let connected = std::mem::replace(&mut self.next, next);
                count += 1;
                tokio::spawn(connection(connected, count, events.clone(), wake.clone()));
            }
        }
    }
}

use platform::bind;
