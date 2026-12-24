//! The server: runs sessions in ptys on this machine and streams them to attached clients.
//!
//! Each session is a real [`Session`] (it answers the program's terminal queries and tracks
//! shell integration) whose raw output is tapped. The tap feeds a [`Mirror`] and forwards the
//! bytes to every attached client, both under the session's fan-out lock, so a client that
//! attaches gets a snapshot of the mirror and then exactly the output after it.
//!
//! Lock order: the I/O thread holds the session's terminal lock while it calls the tap, which
//! takes the fan-out lock. So the fan-out lock is never held while calling anything on the
//! [`Session`] that locks its terminal (`resize`, ...).

use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::{self, BufWriter, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use term_core::{
    FolderProbe, LaunchSpec, Mirror, Palette, Session, SessionEvent, SessionKind, TermDimensions,
};
use workspace_model::AgentId;

use crate::protocol::{
    ClientIdentity, ClientMessage, MAX_FRAME, PROTOCOL_VERSION, ServerMessage, SessionInfo,
    SpawnSpec, read_frame, write_frame,
};

/// A client whose queued output passes this is too slow to follow: it is disconnected, and can
/// attach again to get a fresh snapshot.
const MAX_QUEUED_BYTES: usize = 32 * 1024 * 1024;

/// How often each connection is sent a [`ServerMessage::Ping`].
const PING_INTERVAL: Duration = Duration::from_secs(15);
/// A connection the server hears nothing from for this long is dropped: three pings missed.
const SILENCE_LIMIT: Duration = Duration::from_secs(45);

/// The sessions this server runs. Cheap to clone; every connection shares it.
#[derive(Clone, Default)]
pub struct Server {
    inner: Arc<Inner>,
}

#[derive(Default)]
struct Inner {
    sessions: Mutex<HashMap<u64, Arc<Hosted>>>,
    session_counter: SessionCounter,
    next_client: AtomicU64,
    connections: AtomicUsize,
    /// When the last connection ended or the last session was closed.
    idle_since: Mutex<Option<Instant>>,
    ping: PingTimes,
    /// A client asked the server to stop: it starts no session any more.
    stopping: AtomicBool,
}

/// Gives each session its id. A client that lost its connection asks for its session by id, maybe
/// from a server started since: the ids start at a random place, so that they are not those of
/// another session there.
struct SessionCounter(AtomicU64);

impl SessionCounter {
    /// How many places there are to start at, and how far apart: short enough to be typed in
    /// `agentws-server show <id>`.
    const STARTS: u64 = 1_000_000;
    const SPACING: u64 = 1_000;

    fn next(&self) -> u64 {
        self.0.fetch_add(1, Ordering::AcqRel) + 1
    }
}

impl Default for SessionCounter {
    fn default() -> Self {
        // The standard library's only source of randomness: each state has its own keys.
        let random = RandomState::new().build_hasher().finish();
        Self(AtomicU64::new((random % Self::STARTS) * Self::SPACING))
    }
}

/// Counts a connection while it lives, also when its thread panics: otherwise the daemon
/// would never be idle again.
struct ConnectionCount<'a>(&'a Inner);

impl<'a> ConnectionCount<'a> {
    fn new(inner: &'a Inner) -> Self {
        inner.connections.fetch_add(1, Ordering::AcqRel);
        Self(inner)
    }
}

impl Drop for ConnectionCount<'_> {
    fn drop(&mut self) {
        let mut idle_since = self
            .0
            .idle_since
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *idle_since = Some(Instant::now());
        self.0.connections.fetch_sub(1, Ordering::AcqRel);
    }
}

/// When connections are pinged and dropped: constants, shorter in tests.
#[derive(Clone, Copy)]
struct PingTimes {
    interval: Duration,
    silence_limit: Duration,
}

impl Default for PingTimes {
    fn default() -> Self {
        Self {
            interval: PING_INTERVAL,
            silence_limit: SILENCE_LIMIT,
        }
    }
}

/// What the reader and the watchdog of one connection share.
struct Liveness {
    /// When the connection's last frame arrived.
    last_heard: Mutex<Instant>,
    /// Set once the watchdog dropped the connection as dead.
    dropped: AtomicBool,
}

struct Hosted {
    id: u64,
    kind: String,
    session: Session,
    fanout: Arc<Mutex<Fanout>>,
    /// Held across a resize of the pty and then of the mirror, so two clients resizing at
    /// once leave both at the same size. Not the fan-out lock: the pty reader holds the
    /// terminal's lock while its tap takes the fan-out lock, so resizing under it deadlocks.
    resizing: Mutex<()>,
}

/// What a session's output goes to.
struct Fanout {
    mirror: Mirror,
    /// By connection.
    clients: HashMap<u64, Viewer>,
    title: Option<String>,
    exit: Option<Option<i32>>,
    /// The program's folder as last read, and how to read it (set once it started).
    folder: Option<String>,
    probe: Option<FolderProbe>,
}

impl Fanout {
    /// Read the program's folder again; clients hear when it changed. Called after each
    /// output chunk: a shell prints its prompt after a `cd`, and reading it is one syscall.
    fn refresh_folder(&mut self, session: u64) {
        let Some(folder) = self
            .probe
            .as_ref()
            .and_then(FolderProbe::folder)
            .map(|folder| folder.to_string_lossy().into_owned())
        else {
            return;
        };
        if self.folder.as_ref() == Some(&folder) {
            return;
        }
        self.folder = Some(folder.clone());
        self.broadcast(|| ServerMessage::FolderChanged {
            session,
            folder: folder.clone(),
        });
    }

    fn broadcast(&mut self, message: impl Fn() -> ServerMessage) {
        self.clients
            .retain(|_, viewer| viewer.outbox.send(message()));
    }

    fn broadcast_except(&mut self, client: u64, message: impl Fn() -> ServerMessage) {
        self.clients
            .retain(|&id, viewer| id == client || viewer.outbox.send(message()));
    }

    /// Drop the viewers that other connections of `identity`'s install left: the client lost
    /// them and connected again. Their connections are left to end on their own: another app
    /// instance of the same install may still use them for its own sessions.
    fn drop_replaced(&mut self, client: u64, identity: Option<&ClientIdentity>) {
        let Some(identity) = identity.filter(|identity| !identity.id.is_empty()) else {
            return;
        };
        self.clients.retain(|&id, viewer| {
            id == client
                || viewer
                    .identity
                    .as_ref()
                    .is_none_or(|other| other.id != identity.id)
        });
    }

    /// The machine name of each viewer, sorted.
    fn machines(&self) -> Vec<String> {
        let mut machines: Vec<String> = self
            .clients
            .values()
            .map(|viewer| {
                viewer
                    .identity
                    .as_ref()
                    .map_or_else(String::new, |identity| identity.machine.clone())
            })
            .collect();
        machines.sort();
        machines
    }
}

/// A connection the session's output goes to.
struct Viewer {
    outbox: Outbox,
    /// What the connection said it is, when it did.
    identity: Option<ClientIdentity>,
}

/// The queue of messages to one connection.
#[derive(Clone)]
struct Outbox {
    sender: Sender<ServerMessage>,
    queued: Arc<AtomicUsize>,
    overflowed: Arc<AtomicBool>,
    /// A ping is owed: the writer sends it ahead of the queued messages.
    ping_due: Arc<AtomicBool>,
}

impl Outbox {
    fn new() -> (Self, Receiver<ServerMessage>) {
        let (sender, receiver) = mpsc::channel();
        let outbox = Self {
            sender,
            queued: Arc::new(AtomicUsize::new(0)),
            overflowed: Arc::new(AtomicBool::new(false)),
            ping_due: Arc::new(AtomicBool::new(false)),
        };
        (outbox, receiver)
    }

    /// Have a ping written before the messages already queued, so that a slow link is not
    /// taken for a dead one while it drains a backlog. The queued `Ping` only wakes a
    /// writer blocked on an empty queue: the writer never writes it.
    fn ping(&self) {
        self.ping_due.store(true, Ordering::Release);
        let _ = self.sender.send(ServerMessage::Ping);
    }

    /// Queue a message; `false` once the connection is gone or too far behind.
    fn send(&self, message: ServerMessage) -> bool {
        if self.overflowed.load(Ordering::Acquire) {
            return false;
        }
        let size = queued_size(&message);
        if self.queued.fetch_add(size, Ordering::AcqRel) + size > MAX_QUEUED_BYTES {
            self.overflowed.store(true, Ordering::Release);
            let _ = self.sender.send(ServerMessage::Failed {
                request: 0,
                message: "the connection is too slow for the output; attach again".into(),
            });
            return false;
        }
        self.sender.send(message).is_ok()
    }
}

fn queued_size(message: &ServerMessage) -> usize {
    match message {
        ServerMessage::Output { bytes, .. } => bytes.len(),
        ServerMessage::Attached { snapshot, .. } => snapshot.len(),
        _ => 0,
    }
}

impl Server {
    pub fn new() -> Self {
        Self::default()
    }

    /// A server that pings every `interval` and drops a connection silent for
    /// `silence_limit`.
    #[cfg(all(test, unix))]
    fn with_ping(interval: Duration, silence_limit: Duration) -> Self {
        Self {
            inner: Arc::new(Inner {
                ping: PingTimes {
                    interval,
                    silence_limit,
                },
                ..Inner::default()
            }),
        }
    }

    /// A client has just connected: the idle time starts over, so the daemon doesn't exit
    /// while the connection is being set up (before [`Self::serve_connection`] counts it).
    pub fn connection_accepted(&self) {
        *self.inner.idle_since.lock().unwrap() = Some(Instant::now());
    }

    /// How long the server had no connection and no session; `None` while it has either.
    pub fn idle_for(&self) -> Option<Duration> {
        if self.inner.connections.load(Ordering::Acquire) > 0 || !self.sessions().is_empty() {
            return None;
        }
        let mut idle_since = self.inner.idle_since.lock().unwrap();
        Some(idle_since.get_or_insert_with(Instant::now).elapsed())
    }

    /// Whether a client asked the server to stop ([`ClientMessage::Shutdown`]); its sessions
    /// are closed by then, and the daemon exits.
    pub fn is_stopping(&self) -> bool {
        self.inner.stopping.load(Ordering::Acquire)
    }

    fn sessions(&self) -> MutexGuard<'_, HashMap<u64, Arc<Hosted>>> {
        self.inner.sessions.lock().unwrap()
    }

    fn session(&self, id: u64) -> Option<Arc<Hosted>> {
        self.sessions().get(&id).cloned()
    }

    /// Serve one client connection until it ends: blocks. `hang_up` ends the connection for
    /// both sides from another thread, so that a blocked read returns: called when the client
    /// stopped answering pings.
    pub fn serve_connection(
        &self,
        reader: impl Read,
        writer: impl Write + Send + 'static,
        hang_up: impl FnOnce() + Send + 'static,
    ) {
        let _counted = ConnectionCount::new(&self.inner);
        let client = self.inner.next_client.fetch_add(1, Ordering::AcqRel);
        let (outbox, receiver) = Outbox::new();
        let writer_thread = thread::Builder::new()
            .name(format!("agentws-client-{client}"))
            .spawn({
                let queued = outbox.queued.clone();
                let overflowed = outbox.overflowed.clone();
                let ping_due = outbox.ping_due.clone();
                move || write_messages(writer, &receiver, &queued, &overflowed, &ping_due)
            });
        match writer_thread {
            Ok(_) => {
                if let Err(err) = self.read_messages(client, &outbox, reader, hang_up) {
                    log::info!("client {client}: {err}");
                }
            }
            Err(err) => log::warn!("client {client}: no writer thread: {err}"),
        }
        self.drop_viewers(client);
    }

    /// Take the connection out of every session: it gets no more output and is not counted.
    fn drop_viewers(&self, client: u64) {
        for hosted in self.sessions().values() {
            hosted.fanout.lock().unwrap().clients.remove(&client);
        }
    }

    fn read_messages(
        &self,
        client: u64,
        outbox: &Outbox,
        mut reader: impl Read,
        hang_up: impl FnOnce() + Send + 'static,
    ) -> io::Result<()> {
        let Some(frame) = read_frame(&mut reader)? else {
            return Ok(());
        };
        match ClientMessage::decode(&frame)? {
            ClientMessage::Hello { version } if version == PROTOCOL_VERSION => {
                outbox.send(ServerMessage::Hello {
                    version: PROTOCOL_VERSION,
                });
            }
            ClientMessage::Hello { version } => {
                outbox.send(ServerMessage::Failed {
                    request: 0,
                    message: format!(
                        "the server speaks protocol {PROTOCOL_VERSION}, the app {version}: \
                         install the same version on both machines"
                    ),
                });
                return Ok(());
            }
            other => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("expected a hello, got {other:?}"),
                ));
            }
        }
        // After the hello: the client expects the server's hello first. The watchdog ends
        // when `_stop` drops, as this returns.
        let (liveness, _stop) = self.watch(client, outbox.clone(), hang_up)?;
        let mut connection = Connection {
            client,
            outbox,
            identity: None,
        };
        while let Some(frame) = read_frame(&mut reader)? {
            if outbox.overflowed.load(Ordering::Acquire) || liveness.dropped.load(Ordering::Acquire)
            {
                return Ok(());
            }
            *liveness.last_heard.lock().unwrap() = Instant::now();
            self.handle(&mut connection, ClientMessage::decode(&frame)?);
        }
        Ok(())
    }

    /// Start the connection's watchdog thread: it pings the client and, once the connection
    /// has been silent for the silence limit, drops it from every session and hangs up. It
    /// ends then, or when the returned sender is dropped.
    fn watch(
        &self,
        client: u64,
        outbox: Outbox,
        hang_up: impl FnOnce() + Send + 'static,
    ) -> io::Result<(Arc<Liveness>, Sender<()>)> {
        let liveness = Arc::new(Liveness {
            last_heard: Mutex::new(Instant::now()),
            dropped: AtomicBool::new(false),
        });
        let (stop, stopped) = mpsc::channel();
        let (server, watched) = (self.clone(), liveness.clone());
        thread::Builder::new()
            .name(format!("agentws-ping-{client}"))
            .spawn(move || {
                if !server.ping_until_silent(&watched, &outbox, &stopped) {
                    return;
                }
                watched.dropped.store(true, Ordering::Release);
                log::info!("client {client}: no answer to pings, dropping the connection");
                server.drop_viewers(client);
                hang_up();
            })?;
        Ok((liveness, stop))
    }

    /// Ping the connection every interval: `true` once it has been silent for the silence
    /// limit, `false` when `stopped` says the connection ended. Sleeps in between.
    fn ping_until_silent(
        &self,
        liveness: &Liveness,
        outbox: &Outbox,
        stopped: &Receiver<()>,
    ) -> bool {
        let times = self.inner.ping;
        let mut next_ping = Instant::now() + times.interval;
        loop {
            let now = Instant::now();
            let silent_at = *liveness.last_heard.lock().unwrap() + times.silence_limit;
            if now >= silent_at {
                return true;
            }
            if now >= next_ping {
                outbox.ping();
                next_ping = now + times.interval;
            }
            let wake = next_ping.min(silent_at);
            match stopped.recv_timeout(wake.saturating_duration_since(now)) {
                Err(RecvTimeoutError::Timeout) => {}
                Ok(()) | Err(RecvTimeoutError::Disconnected) => return false,
            }
        }
    }

    fn handle(&self, connection: &mut Connection, message: ClientMessage) {
        let (client, outbox) = (connection.client, connection.outbox);
        match message {
            // A pong only had to arrive: the reader noted when.
            ClientMessage::Hello { .. } | ClientMessage::Pong => {}
            ClientMessage::Identify(identity) => connection.identity = Some(identity),
            ClientMessage::Spawn {
                request,
                spec,
                size,
            } => match self.spawn(&spec, size) {
                Ok(hosted) => self.attach(connection, request, &hosted, size),
                Err(err) => {
                    outbox.send(ServerMessage::Failed {
                        request,
                        message: err.to_string(),
                    });
                }
            },
            ClientMessage::Attach {
                request,
                session,
                size,
            } => match self.session(session) {
                Some(hosted) => self.attach(connection, request, &hosted, size),
                None => {
                    outbox.send(ServerMessage::Failed {
                        request,
                        message: format!("no session {session} on the server"),
                    });
                }
            },
            ClientMessage::Detach { session } => {
                if let Some(hosted) = self.session(session) {
                    hosted.fanout.lock().unwrap().clients.remove(&client);
                }
            }
            ClientMessage::List { request } => {
                let mut sessions: Vec<SessionInfo> = self
                    .sessions()
                    .values()
                    .map(|hosted| hosted.info())
                    .collect();
                sessions.sort_by_key(|info| info.id);
                outbox.send(ServerMessage::Sessions { request, sessions });
            }
            ClientMessage::Input { session, bytes } => {
                if let Some(hosted) = self.session(session) {
                    hosted.session.write(bytes);
                }
            }
            ClientMessage::Resize { session, size } => {
                if let Some(hosted) = self.session(session) {
                    hosted.resize(client, size);
                }
            }
            ClientMessage::Close { session } => self.close(session),
            ClientMessage::Show {
                request,
                session,
                scrollback,
            } => match self.session(session) {
                Some(hosted) => {
                    outbox.send(hosted.text(request, scrollback));
                }
                None => {
                    outbox.send(ServerMessage::Failed {
                        request,
                        message: format!("no session {session}"),
                    });
                }
            },
            ClientMessage::Shutdown { request } => {
                let sessions = self.shut_down();
                outbox.send(ServerMessage::Sessions { request, sessions });
            }
        }
    }

    /// Stop starting sessions and close every one; returns them as they were.
    fn shut_down(&self) -> Vec<SessionInfo> {
        self.inner.stopping.store(true, Ordering::Release);
        let mut sessions: Vec<SessionInfo> = self
            .sessions()
            .values()
            .map(|hosted| hosted.info())
            .collect();
        sessions.sort_by_key(|info| info.id);
        for info in &sessions {
            self.close(info.id);
        }
        log::info!("stopping: {} sessions closed", sessions.len());
        sessions
    }

    fn spawn(&self, spec: &SpawnSpec, size: TermDimensions) -> io::Result<Arc<Hosted>> {
        if self.is_stopping() {
            return Err(io::Error::other("the server is stopping"));
        }
        let launch = launch_spec(spec)?;
        let id = self.inner.session_counter.next();
        let fanout = Arc::new(Mutex::new(Fanout {
            mirror: Mirror::new(size, Arc::new(|_| {})),
            clients: HashMap::new(),
            title: None,
            exit: None,
            folder: None,
            probe: None,
        }));
        // Weak: the fan-out's folder probe holds the session, which holds this callback.
        let events = Arc::downgrade(&fanout);
        let callback = Arc::new(move |event| {
            let Some(events) = events.upgrade() else {
                return;
            };
            match event {
                SessionEvent::Exited(code) => {
                    let mut fanout = events.lock().unwrap();
                    fanout.exit = Some(code);
                    fanout.broadcast(|| ServerMessage::Exited { session: id, code });
                }
                SessionEvent::TitleChanged(title) => events.lock().unwrap().title = title,
                _ => {}
            }
        });
        let output = fanout.clone();
        let tap = Box::new(move |bytes: &[u8]| {
            let mut fanout = output.lock().unwrap();
            fanout.mirror.feed(bytes);
            fanout.broadcast(|| ServerMessage::Output {
                session: id,
                bytes: bytes.to_vec(),
            });
            fanout.refresh_folder(id);
        });
        let session =
            Session::spawn_with_tap(id, &launch, size, Palette::default(), callback, Some(tap))?;
        {
            let mut fanout = fanout.lock().unwrap();
            fanout.probe = Some(session.folder_probe());
            fanout.refresh_folder(id);
        }
        let hosted = Arc::new(Hosted {
            id,
            kind: spec.kind.clone(),
            session,
            fanout,
            resizing: Mutex::new(()),
        });
        self.sessions().insert(id, hosted.clone());
        log::info!("session {id} started: {:?}", launch.program);
        Ok(hosted)
    }

    fn attach(&self, connection: &Connection, request: u32, hosted: &Hosted, size: TermDimensions) {
        let (client, outbox) = (connection.client, connection.outbox);
        let _resizing = hosted.resizing.lock().unwrap();
        // Before the fan-out lock: resizing locks the session's terminal.
        hosted.session.resize(size);
        let mut fanout = hosted.fanout.lock().unwrap();
        // First: the lost connection is neither counted in `info` nor sent a resize.
        fanout.drop_replaced(client, connection.identity.as_ref());
        let resized = fanout.mirror.size() != size;
        fanout.mirror.resize(size);
        fanout.refresh_folder(hosted.id);
        let info = hosted.info_locked(&fanout);
        // The peer refuses a longer frame: the oldest scrollback goes instead.
        let envelope = ServerMessage::Attached {
            request,
            info: info.clone(),
            snapshot: Vec::new(),
        }
        .encode()
        .len();
        let snapshot = fanout
            .mirror
            .snapshot_within(MAX_FRAME.saturating_sub(envelope));
        let exit = fanout.exit;
        if resized {
            fanout.broadcast_except(client, || ServerMessage::Resized {
                session: hosted.id,
                size,
            });
        }
        if !outbox.send(ServerMessage::Attached {
            request,
            info,
            snapshot,
        }) {
            return;
        }
        // Counted even after the exit: it still shows the session, until it closes it.
        fanout.clients.insert(
            client,
            Viewer {
                outbox: outbox.clone(),
                identity: connection.identity.clone(),
            },
        );
        if let Some(code) = exit {
            outbox.send(ServerMessage::Exited {
                session: hosted.id,
                code,
            });
        }
    }

    fn close(&self, session: u64) {
        let Some(hosted) = self.sessions().remove(&session) else {
            return;
        };
        {
            let mut fanout = hosted.fanout.lock().unwrap();
            if fanout.exit.is_none() {
                fanout.exit = Some(None);
                fanout.broadcast(|| ServerMessage::Exited {
                    session,
                    code: None,
                });
            }
            fanout.clients.clear();
        }
        if self.sessions().is_empty() {
            *self.inner.idle_since.lock().unwrap() = Some(Instant::now());
        }
        log::info!("session {session} closed");
        // Dropping the last `Hosted` hangs up on the program.
    }
}

impl Hosted {
    /// The answer to [`ClientMessage::Show`]: the mirror's text, read without attaching or
    /// resizing, so also for an exited session.
    fn text(&self, request: u32, scrollback: bool) -> ServerMessage {
        let (mut lines, screen) = {
            let fanout = self.fanout.lock().unwrap();
            let screen = usize::from(fanout.mirror.size().lines);
            (fanout.mirror.text(scrollback), screen)
        };
        // The peer refuses a longer frame: the oldest scrollback goes instead.
        let envelope = ServerMessage::Text {
            request,
            lines: Vec::new(),
        }
        .encode()
        .len();
        drop_oldest_to_fit(&mut lines, screen, MAX_FRAME.saturating_sub(envelope));
        ServerMessage::Text { request, lines }
    }

    fn info(&self) -> SessionInfo {
        self.info_locked(&self.fanout.lock().unwrap())
    }

    fn info_locked(&self, fanout: &Fanout) -> SessionInfo {
        SessionInfo {
            id: self.id,
            kind: self.kind.clone(),
            size: fanout.mirror.size(),
            title: fanout.title.clone(),
            exit: fanout.exit,
            folder: fanout.folder.clone(),
            clients: fanout.machines(),
        }
    }

    fn resize(&self, client: u64, size: TermDimensions) {
        let _resizing = self.resizing.lock().unwrap();
        self.session.resize(size);
        let mut fanout = self.fanout.lock().unwrap();
        if fanout.mirror.size() != size {
            fanout.mirror.resize(size);
            fanout.broadcast_except(client, || ServerMessage::Resized {
                session: self.id,
                size,
            });
        }
    }
}

/// One client connection, as its messages are handled.
struct Connection<'a> {
    client: u64,
    outbox: &'a Outbox,
    /// Set by [`ClientMessage::Identify`].
    identity: Option<ClientIdentity>,
}

/// Drop the oldest of `lines` until they encode (each a length and its text) within
/// `max_bytes`, keeping the last `keep` (the screen) whatever their size.
fn drop_oldest_to_fit(lines: &mut Vec<String>, keep: usize, max_bytes: usize) {
    const LENGTH: usize = size_of::<u32>();
    let droppable = lines.len().saturating_sub(keep);
    let mut excess = lines
        .iter()
        .map(|line| LENGTH + line.len())
        .sum::<usize>()
        .saturating_sub(max_bytes);
    let mut dropped = 0;
    while excess > 0 && dropped < droppable {
        excess = excess.saturating_sub(LENGTH + lines[dropped].len());
        dropped += 1;
    }
    lines.drain(..dropped);
}

/// The folder a client asked for, with `~` standing for `home`. An error when it isn't a folder:
/// the program would start in the server's own folder without a word.
fn session_folder(asked: &str, home: Option<PathBuf>) -> io::Result<PathBuf> {
    let in_home = asked
        .strip_prefix('~')
        .filter(|rest| rest.is_empty() || rest.starts_with(std::path::is_separator));
    let folder = match (in_home, home) {
        (Some(rest), Some(home)) => home.join(rest.trim_start_matches(std::path::is_separator)),
        _ => PathBuf::from(asked),
    };
    if !folder.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            format!("not a folder on the server: {asked}"),
        ));
    }
    Ok(folder)
}

fn launch_spec(spec: &SpawnSpec) -> io::Result<LaunchSpec> {
    let kind = if spec.kind.is_empty() {
        SessionKind::Shell
    } else {
        let agent = AgentId::from_cli_selector(&spec.kind).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("unknown session kind {:?}", spec.kind),
            )
        })?;
        SessionKind::Agent(agent)
    };
    let folder = spec
        .cwd
        .as_deref()
        .map(|asked| session_folder(asked, std::env::home_dir()))
        .transpose()?;
    let mut launch = LaunchSpec::new(kind, spec.program.clone(), spec.args.clone(), folder);
    launch.env = spec.env.iter().cloned().collect();
    Ok(launch)
}

/// Write queued messages until the connection or the queue ends; flushes once the queue is
/// empty, so a burst of output goes out in few writes. A ping that is due goes out before the
/// next message, whole frames only.
fn write_messages(
    writer: impl Write,
    receiver: &Receiver<ServerMessage>,
    queued: &AtomicUsize,
    overflowed: &AtomicBool,
    ping_due: &AtomicBool,
) {
    let mut writer = BufWriter::with_capacity(64 * 1024, writer);
    while let Ok(message) = receiver.recv() {
        let mut next = Some(message);
        while let Some(message) = next.take() {
            if ping_due.swap(false, Ordering::AcqRel)
                && write_frame(&mut writer, &ServerMessage::Ping.encode()).is_err()
            {
                return;
            }
            // Only a wake-up for the ping above (see `Outbox::ping`).
            if message == ServerMessage::Ping {
                next = receiver.try_recv().ok();
                continue;
            }
            let last = matches!(message, ServerMessage::Failed { request: 0, .. });
            if write_frame(&mut writer, &message.encode()).is_err() {
                return;
            }
            queued.fetch_sub(queued_size(&message), Ordering::AcqRel);
            if last && overflowed.load(Ordering::Acquire) {
                let _ = writer.flush();
                return;
            }
            next = receiver.try_recv().ok();
        }
        if writer.flush().is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests;
