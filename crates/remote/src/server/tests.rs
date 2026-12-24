//! A server and clients in this process, over socket pairs.
#![cfg(unix)]

use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::mpsc::Receiver;

use super::*;
use crate::client::{Client, LocalView, RemoteSession};
use term_core::EventCallback;

const TIMEOUT: Duration = Duration::from_secs(10);

fn wait_until(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + TIMEOUT;
    while !condition() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

/// Serve `server_end` on a thread; hanging up shuts the socket down.
fn serve(server: &Server, server_end: UnixStream) {
    let server = server.clone();
    thread::spawn(move || {
        let reader = server_end.try_clone().unwrap();
        let socket = server_end.try_clone().unwrap();
        server.serve_connection(reader, server_end, move || {
            drop(socket.shutdown(Shutdown::Both));
        });
    });
}

/// A client connected to `server`, its end of the connection (to cut it), and a receiver of
/// its disconnect reason.
fn connect(server: &Server) -> (Client, UnixStream, Receiver<String>) {
    connect_as(server, None)
}

/// As [`connect`], identified as `identity`.
fn connect_as(
    server: &Server,
    identity: Option<ClientIdentity>,
) -> (Client, UnixStream, Receiver<String>) {
    let (client_end, server_end) = UnixStream::pair().unwrap();
    serve(server, server_end);
    let (disconnected, reason) = mpsc::channel();
    let cut = client_end.try_clone().unwrap();
    let client = Client::connect(
        client_end.try_clone().unwrap(),
        client_end,
        identity,
        Box::new(move |why| drop(disconnected.send(why))),
    )
    .unwrap();
    (client, cut, reason)
}

fn shell(script: Option<&str>) -> SpawnSpec {
    SpawnSpec {
        program: Some("sh".into()),
        args: script
            .map(|script| vec!["-c".into(), script.into()])
            .unwrap_or_default(),
        // A plain prompt, whatever the user's rc files say.
        env: vec![("PS1".into(), "$ ".into()), ("ENV".into(), String::new())],
        ..SpawnSpec::default()
    }
}

fn size(columns: u16, lines: u16) -> TermDimensions {
    TermDimensions::new(columns, lines)
}

fn view(callback: EventCallback) -> LocalView {
    LocalView {
        id: 100,
        palette: Palette::default(),
        callback,
    }
}

fn quiet() -> LocalView {
    view(Arc::new(|_| {}))
}

fn screen_contains(remote: &RemoteSession, text: &str) -> bool {
    remote
        .session
        .visible_text()
        .iter()
        .any(|line| line.contains(text))
}

fn events() -> (EventCallback, Arc<Mutex<Vec<SessionEvent>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let recorder = seen.clone();
    (
        Arc::new(move |event| recorder.lock().unwrap().push(event)),
        seen,
    )
}

#[test]
fn a_spawned_shell_runs_what_is_typed() {
    let server = Server::new();
    let (client, _, _) = connect(&server);
    let (callback, seen) = events();
    let remote = client
        .spawn(shell(None), size(40, 6), view(callback))
        .unwrap();
    assert_eq!(remote.session.id(), 100);
    assert_eq!(remote.session.kind(), SessionKind::Shell);
    remote.session.write(b"echo $((6 * 7))\n".to_vec());
    wait_until("the answer", || screen_contains(&remote, "42"));
    assert!(seen.lock().unwrap().contains(&SessionEvent::Wakeup));
    assert!(!remote.session.has_exited());
}

#[test]
fn a_session_outlives_its_connection_and_reattaches_with_its_screen() {
    let server = Server::new();
    let (client, cut, reason) = connect(&server);
    let (callback, seen) = events();
    let remote = client
        .spawn(shell(None), size(40, 6), view(callback))
        .unwrap();
    assert_eq!(remote.session.remote_id(), Some(remote.info.id));
    remote.session.write(b"echo before-$((1 + 1))\n".to_vec());
    wait_until("the output", || screen_contains(&remote, "before-2"));
    // The network goes away.
    cut.shutdown(Shutdown::Both).unwrap();
    let why = reason.recv_timeout(TIMEOUT).unwrap();
    assert!(!why.is_empty());
    wait_until("the tab to see it", || remote.session.has_exited());
    // Disconnected, not exited: the tab can attach again.
    let ends: Vec<_> = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|event| {
            matches!(
                event,
                SessionEvent::Exited(_) | SessionEvent::Disconnected(_)
            )
        })
        .cloned()
        .collect();
    assert_eq!(ends, [SessionEvent::Disconnected(why)]);
    assert!(!client.is_connected());
    // Dropping the tab now cannot end the session: it is out of reach.
    let id = remote.info.id;
    drop(remote);

    let (client, _, _) = connect(&server);
    let sessions = client.list().unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].id, id);
    assert_eq!(sessions[0].exit, None);
    let again = client
        .reattach(id, size(50, 8), quiet())
        .unwrap()
        .expect("the session is still there");
    // The snapshot shows what was there before.
    assert!(screen_contains(&again, "before-2"));
    assert_eq!(again.session.size(), size(50, 8));
    again.session.write(b"echo after-$((2 + 2))\n".to_vec());
    wait_until("new output", || screen_contains(&again, "after-4"));
}

#[test]
fn reattaching_to_a_session_closed_meanwhile_finds_it_gone() {
    let server = Server::new();
    let (client, cut, reason) = connect(&server);
    let remote = client.spawn(shell(None), size(40, 6), quiet()).unwrap();
    let id = remote.info.id;
    cut.shutdown(Shutdown::Both).unwrap();
    reason.recv_timeout(TIMEOUT).unwrap();
    drop(remote);
    // Closed on the server (`agentws-server close`) while this app was away.
    let (other, _, _) = connect(&server);
    other.close(id).unwrap();
    wait_until("the close", || other.list().unwrap().is_empty());
    assert!(other.reattach(id, size(40, 6), quiet()).unwrap().is_none());
}

#[test]
fn a_session_that_exited_while_away_reattaches_as_exited() {
    let server = Server::new();
    let (client, cut, reason) = connect(&server);
    let script = "read line; echo done-$line; exit 4";
    let remote = client
        .spawn(shell(Some(script)), size(40, 6), quiet())
        .unwrap();
    let id = remote.info.id;
    cut.shutdown(Shutdown::Both).unwrap();
    reason.recv_timeout(TIMEOUT).unwrap();
    drop(remote);
    // Another client makes it finish while this one is away.
    let (other, _, _) = connect(&server);
    let helper = other.attach(id, size(40, 6), quiet()).unwrap();
    helper.session.write(b"x\n".to_vec());
    wait_until("the exit", || helper.session.has_exited());
    let (callback, seen) = events();
    let (client, _, _) = connect(&server);
    let again = client
        .reattach(id, size(40, 6), view(callback))
        .unwrap()
        .expect("an exited session stays listed");
    assert!(again.session.has_exited());
    assert_eq!(again.session.exit_code(), Some(4));
    assert!(screen_contains(&again, "done-x"));
    assert!(
        seen.lock()
            .unwrap()
            .contains(&SessionEvent::Exited(Some(4)))
    );
}

#[test]
fn an_exit_is_reported_to_attached_clients_and_late_ones() {
    let server = Server::new();
    let (client, _, _) = connect(&server);
    let (callback, seen) = events();
    let remote = client
        .spawn(shell(Some("echo bye; exit 3")), size(30, 4), view(callback))
        .unwrap();
    wait_until("the exit", || remote.session.has_exited());
    assert_eq!(remote.session.exit_code(), Some(3));
    assert!(screen_contains(&remote, "bye"));
    assert!(
        seen.lock()
            .unwrap()
            .contains(&SessionEvent::Exited(Some(3)))
    );
    // An exited session stays listed until it is closed.
    assert_eq!(client.list().unwrap()[0].exit, Some(Some(3)));
    let (other, _, _) = connect(&server);
    let late = other.attach(remote.info.id, size(30, 4), quiet()).unwrap();
    assert!(late.session.has_exited());
    assert_eq!(late.session.exit_code(), Some(3));
    assert!(screen_contains(&late, "bye"));
    // Closing the tab ends the session for everyone.
    drop(remote);
    wait_until("the session to leave the list", || {
        client.list().unwrap().is_empty()
    });
}

#[test]
fn clients_follow_each_others_resizes_and_closes() {
    let server = Server::new();
    let (first, _, _) = connect(&server);
    let (second, _, _) = connect(&server);
    let one = first.spawn(shell(None), size(40, 6), quiet()).unwrap();
    let (callback, seen) = events();
    let two = second
        .attach(one.info.id, size(40, 6), view(callback))
        .unwrap();
    one.session.write(b"echo shared\n".to_vec());
    wait_until("output on the other client", || {
        screen_contains(&two, "shared")
    });
    one.session.resize(size(60, 10));
    wait_until("the resize", || two.session.size() == size(60, 10));
    drop(one);
    wait_until("the close", || two.session.has_exited());
    assert!(seen.lock().unwrap().contains(&SessionEvent::Exited(None)));
    assert!(second.list().unwrap().is_empty());
}

#[test]
fn a_session_lists_its_attached_clients_but_not_the_one_listing() {
    let server = Server::new();
    let (first, _, _) = connect(&server);
    let (second, cut, reason) = connect(&server);
    let (lister, _, _) = connect(&server);
    let one = first.spawn(shell(None), size(40, 6), quiet()).unwrap();
    assert_eq!(lister.list().unwrap()[0].clients.len(), 1);
    let _two = second.attach(one.info.id, size(40, 6), quiet()).unwrap();
    assert_eq!(lister.list().unwrap()[0].clients.len(), 2);
    cut.shutdown(Shutdown::Both).unwrap();
    reason.recv_timeout(TIMEOUT).unwrap();
    wait_until("the server to drop the cut client", || {
        lister.list().unwrap()[0].clients.len() == 1
    });
}

fn identity(id: &str, machine: &str) -> Option<ClientIdentity> {
    Some(ClientIdentity {
        id: id.into(),
        machine: machine.into(),
    })
}

#[test]
fn a_session_names_the_machines_of_its_attached_clients() {
    let server = Server::new();
    let (first, _, _) = connect_as(&server, identity("id-one", "laptop"));
    let (second, _, _) = connect_as(&server, identity("id-two", "desktop"));
    let (anonymous, _, _) = connect(&server);
    let (lister, _, _) = connect(&server);
    let one = first.spawn(shell(None), size(40, 6), quiet()).unwrap();
    assert_eq!(lister.list().unwrap()[0].clients, ["laptop"]);
    let _two = second.attach(one.info.id, size(40, 6), quiet()).unwrap();
    let _three = anonymous.attach(one.info.id, size(40, 6), quiet()).unwrap();
    assert_eq!(lister.list().unwrap()[0].clients, ["", "desktop", "laptop"]);
}

#[test]
fn a_client_attaching_again_replaces_its_lost_connection_at_once() {
    let server = Server::new();
    let (lost, cut, reason) = connect_as(&server, identity("install", "laptop"));
    let (lister, _, _) = connect(&server);
    let one = lost.spawn(shell(None), size(40, 6), quiet()).unwrap();
    // The same install connects again while the server still holds the lost connection.
    let (again, _, _) = connect_as(&server, identity("install", "laptop"));
    let attached = again.attach(one.info.id, size(40, 6), quiet()).unwrap();
    assert_eq!(attached.info.clients, Vec::<String>::new());
    assert_eq!(lister.list().unwrap()[0].clients, ["laptop"]);
    // The old connection is left open (another instance may use it), out of the session.
    assert!(lost.is_connected());
    cut.shutdown(Shutdown::Both).unwrap();
    reason.recv_timeout(TIMEOUT).unwrap();
    wait_until("the server to end the lost connection", || {
        server.inner.connections.load(Ordering::Acquire) == 2
    });
    attached.session.write(b"echo still here\n".to_vec());
    wait_until("output on the new connection", || {
        screen_contains(&attached, "still here")
    });
    assert_eq!(lister.list().unwrap()[0].clients, ["laptop"]);
}

#[test]
fn clients_without_an_id_or_with_an_empty_one_are_never_replaced() {
    let server = Server::new();
    let (first, _, _) = connect(&server);
    let (second, _, _) = connect(&server);
    let (empty, _, _) = connect_as(&server, identity("", "a"));
    let (empty_too, _, _) = connect_as(&server, identity("", "b"));
    let (lister, _, _) = connect(&server);
    let one = first.spawn(shell(None), size(40, 6), quiet()).unwrap();
    let _two = second.attach(one.info.id, size(40, 6), quiet()).unwrap();
    let _three = empty.attach(one.info.id, size(40, 6), quiet()).unwrap();
    let _four = empty_too.attach(one.info.id, size(40, 6), quiet()).unwrap();
    assert_eq!(lister.list().unwrap()[0].clients, ["", "", "a", "b"]);
}

#[test]
fn a_client_attaching_after_the_exit_is_counted_and_told_of_it() {
    let server = Server::new();
    let (first, _, _) = connect(&server);
    let (lister, _, _) = connect(&server);
    let one = first
        .spawn(shell(Some("exit 5")), size(30, 4), quiet())
        .unwrap();
    wait_until("the exit", || one.session.has_exited());
    assert_eq!(lister.list().unwrap()[0].clients.len(), 1);
    let (second, _, _) = connect(&server);
    let (callback, seen) = events();
    let late = second
        .attach(one.info.id, size(30, 4), view(callback))
        .unwrap();
    assert!(late.session.has_exited());
    assert_eq!(late.session.exit_code(), Some(5));
    assert_eq!(lister.list().unwrap()[0].clients.len(), 2);
    wait_until("the exit event", || {
        seen.lock()
            .unwrap()
            .contains(&SessionEvent::Exited(Some(5)))
    });
}

#[test]
fn a_client_attaching_again_to_an_exited_session_replaces_its_lost_connection() {
    let server = Server::new();
    let (lost, _, _) = connect_as(&server, identity("install", "laptop"));
    let (lister, _, _) = connect(&server);
    let one = lost
        .spawn(shell(Some("exit 5")), size(30, 4), quiet())
        .unwrap();
    wait_until("the exit", || one.session.has_exited());
    let (again, _, _) = connect_as(&server, identity("install", "laptop"));
    let attached = again.attach(one.info.id, size(30, 4), quiet()).unwrap();
    assert_eq!(attached.session.exit_code(), Some(5));
    assert_eq!(lister.list().unwrap()[0].clients, ["laptop"]);
}

/// A connection speaking the protocol by hand: past the hello, with no identity yet.
fn raw_connect(server: &Server) -> UnixStream {
    let (mut client_end, server_end) = UnixStream::pair().unwrap();
    serve(server, server_end);
    let hello = ClientMessage::Hello {
        version: PROTOCOL_VERSION,
    };
    write_frame(&mut client_end, &hello.encode()).unwrap();
    let frame = read_frame(&mut client_end).unwrap().unwrap();
    assert!(matches!(
        ServerMessage::decode(&frame).unwrap(),
        ServerMessage::Hello { .. }
    ));
    client_end
}

/// Send `message` on a raw connection and wait for the server's answer to `request`.
fn raw_request(stream: &mut UnixStream, request: u32, message: &ClientMessage) -> ServerMessage {
    write_frame(stream, &message.encode()).unwrap();
    loop {
        let frame = read_frame(stream).unwrap().unwrap();
        match ServerMessage::decode(&frame).unwrap() {
            answer @ (ServerMessage::Attached { request: id, .. }
            | ServerMessage::Failed { request: id, .. })
                if id == request =>
            {
                return answer;
            }
            _ => {}
        }
    }
}

#[test]
fn an_identity_applies_only_to_the_attaches_that_follow_it() {
    let server = Server::new();
    let (first, _, _) = connect(&server);
    let (lister, _, _) = connect(&server);
    let one = first.spawn(shell(None), size(40, 6), quiet()).unwrap();
    let two = first.spawn(shell(None), size(40, 6), quiet()).unwrap();
    let mut raw = raw_connect(&server);
    let attach = |request, session| ClientMessage::Attach {
        request,
        session,
        size: size(40, 6),
    };
    let answer = raw_request(&mut raw, 1, &attach(1, one.info.id));
    assert!(
        matches!(answer, ServerMessage::Attached { .. }),
        "{answer:?}"
    );
    let late = ClientMessage::Identify(identity("install", "raw-box").unwrap());
    write_frame(&mut raw, &late.encode()).unwrap();
    let answer = raw_request(&mut raw, 2, &attach(2, two.info.id));
    assert!(
        matches!(answer, ServerMessage::Attached { .. }),
        "{answer:?}"
    );
    let sessions = lister.list().unwrap();
    assert_eq!(sessions[0].clients, ["", ""]);
    assert_eq!(sessions[1].clients, ["", "raw-box"]);
    // The same install attaching session one keeps the viewer that attached unnamed.
    let (again, _, _) = connect_as(&server, identity("install", "laptop"));
    let _three = again.attach(one.info.id, size(40, 6), quiet()).unwrap();
    assert_eq!(lister.list().unwrap()[0].clients, ["", "", "laptop"]);
}

#[test]
fn a_connection_that_stops_answering_is_dropped_and_hung_up() {
    let server = Server::with_ping(Duration::from_millis(50), Duration::from_millis(500));
    let (first, _, _) = connect(&server);
    let one = first.spawn(shell(None), size(40, 6), quiet()).unwrap();
    // A client whose network dropped after it attached: it sends nothing, not even pongs.
    let mut silent = raw_connect(&server);
    let attach = ClientMessage::Attach {
        request: 1,
        session: one.info.id,
        size: size(40, 6),
    };
    let answer = raw_request(&mut silent, 1, &attach);
    assert!(
        matches!(answer, ServerMessage::Attached { .. }),
        "{answer:?}"
    );
    assert_eq!(first.list().unwrap()[0].clients.len(), 2);
    wait_until("the server to drop the silent client", || {
        first.list().unwrap()[0].clients.len() == 1
    });
    // It was pinged, then hung up on: its stream ends, and so does the connection.
    silent.set_read_timeout(Some(TIMEOUT)).unwrap();
    let mut pinged = false;
    while let Ok(Some(frame)) = read_frame(&mut silent) {
        pinged |= ServerMessage::decode(&frame).unwrap() == ServerMessage::Ping;
    }
    assert!(pinged);
    wait_until("the connection to end", || {
        server.inner.connections.load(Ordering::Acquire) == 1
    });
    assert!(first.is_connected());
}

#[test]
fn a_ping_is_written_ahead_of_the_output_queued_for_a_slow_client() {
    const BACKLOG: usize = 8_000_000;
    const BEFORE_BACKLOG_DRAINS: usize = 2 * 1024 * 1024;
    // A silence limit far above the test: the client reads late but is not dropped.
    let server = Server::with_ping(Duration::from_secs(1), Duration::from_secs(30));
    let (first, _, _) = connect(&server);
    // The burst starts after the attach, so it all queues for the client that isn't reading.
    let script = format!("sleep 0.1; head -c {BACKLOG} /dev/zero | tr '\\0' x; sleep 30");
    let one = first
        .spawn(shell(Some(&script)), size(40, 6), quiet())
        .unwrap();
    let mut slow = raw_connect(&server);
    let attach = ClientMessage::Attach {
        request: 1,
        session: one.info.id,
        size: size(40, 6),
    };
    let answer = raw_request(&mut slow, 1, &attach);
    assert!(
        matches!(answer, ServerMessage::Attached { .. }),
        "{answer:?}"
    );
    // The burst is queued and a ping is due (at 1 s) by the time the client starts reading.
    thread::sleep(Duration::from_millis(1800));
    slow.set_read_timeout(Some(TIMEOUT)).unwrap();
    let mut output = 0;
    loop {
        let frame = read_frame(&mut slow)
            .unwrap()
            .expect("the connection ended");
        match ServerMessage::decode(&frame).unwrap() {
            ServerMessage::Output { bytes, .. } => output += bytes.len(),
            // Pings sent before the burst sit in the socket's buffer, ahead of the output.
            ServerMessage::Ping if output > 0 => break,
            _ => {}
        }
    }
    assert!(
        output < BEFORE_BACKLOG_DRAINS,
        "the ping came after {output} of {BACKLOG} bytes of queued output"
    );
}

#[test]
fn a_client_answering_pings_stays_attached_while_idle() {
    // A limit long enough that a loaded CI machine stalling a thread doesn't drop the client.
    let server = Server::with_ping(Duration::from_millis(50), Duration::from_millis(500));
    let (client, _, reason) = connect(&server);
    let _one = client.spawn(shell(None), size(40, 6), quiet()).unwrap();
    // Idle for several silence limits: only its pongs show it is there.
    thread::sleep(Duration::from_millis(1500));
    assert!(client.is_connected());
    assert!(reason.try_recv().is_err());
    assert_eq!(client.list().unwrap()[0].clients.len(), 1);
    assert_eq!(server.inner.connections.load(Ordering::Acquire), 1);
}

#[test]
fn bad_requests_fail_without_ending_the_connection() {
    let server = Server::new();
    let (client, _, _) = connect(&server);
    let unknown_kind = SpawnSpec {
        kind: "no-such-agent".into(),
        ..shell(None)
    };
    let err = client
        .spawn(unknown_kind, size(20, 4), quiet())
        .err()
        .unwrap();
    assert!(err.to_string().contains("no-such-agent"), "{err}");
    let err = client.attach(999, size(20, 4), quiet()).err().unwrap();
    assert!(err.to_string().contains("no session 999"), "{err}");
    assert!(client.is_connected());
    assert!(client.list().unwrap().is_empty());
}

#[test]
fn a_launch_becomes_a_spawn_spec() {
    let mut launch = LaunchSpec::agent(
        workspace_model::agents::CLAUDE,
        Some(PathBuf::from("/srv/project")),
    );
    launch.args = vec!["--continue".into()];
    launch.env.insert("B".into(), "2".into());
    launch.env.insert("A".into(), "1".into());
    let spec = SpawnSpec::from_launch(&launch);
    assert_eq!(spec.kind, "claude");
    assert_eq!(spec.program.as_deref(), Some("claude"));
    assert_eq!(spec.args, ["--continue"]);
    assert_eq!(spec.cwd.as_deref(), Some("/srv/project"));
    assert_eq!(
        spec.env,
        [("A".into(), "1".into()), ("B".into(), "2".into())]
    );
    assert_eq!(SpawnSpec::from_launch(&LaunchSpec::shell(None)).kind, "");
}

#[test]
fn another_protocol_version_is_refused() {
    let server = Server::new();
    let (mut client_end, server_end) = UnixStream::pair().unwrap();
    serve(&server, server_end);
    let hello = ClientMessage::Hello {
        version: PROTOCOL_VERSION + 1,
    };
    write_frame(&mut client_end, &hello.encode()).unwrap();
    let frame = read_frame(&mut client_end).unwrap().unwrap();
    let ServerMessage::Failed { request, message } = ServerMessage::decode(&frame).unwrap() else {
        panic!("expected a failure");
    };
    assert_eq!(request, 0);
    assert!(message.contains("protocol"), "{message}");
}

#[test]
fn the_client_hears_when_the_server_goes_away() {
    let (client_end, server_end) = UnixStream::pair().unwrap();
    // A server that answers the hello, then hangs up.
    thread::spawn(move || {
        let mut stream = server_end;
        read_frame(&mut stream).unwrap();
        let hello = ServerMessage::Hello {
            version: PROTOCOL_VERSION,
        };
        write_frame(&mut stream, &hello.encode()).unwrap();
    });
    let (disconnected, reason) = mpsc::channel();
    let client = Client::connect(
        client_end.try_clone().unwrap(),
        client_end,
        None,
        Box::new(move |why| drop(disconnected.send(why))),
    )
    .unwrap();
    let why = reason.recv_timeout(TIMEOUT).unwrap();
    assert!(why.contains("closed"), "{why}");
    assert!(!client.is_connected());
    assert!(client.list().is_err());
}

#[test]
fn the_server_is_idle_only_without_connections_and_sessions() {
    let server = Server::new();
    assert!(server.idle_for().is_some());
    let (client, cut, _) = connect(&server);
    wait_until("the connection", || server.idle_for().is_none());
    let remote = client.spawn(shell(None), size(20, 4), quiet()).unwrap();
    cut.shutdown(Shutdown::Both).unwrap();
    wait_until("the disconnect", || !client.is_connected());
    // The session keeps the server busy.
    thread::sleep(Duration::from_millis(50));
    assert!(server.idle_for().is_none());
    drop(remote);
}

/// Reading a program's folder needs `/proc`.
#[cfg(target_os = "linux")]
#[test]
fn clients_hear_the_folder_a_shell_moves_to() {
    let base = std::env::temp_dir().join(format!("agentws-folder-{}", std::process::id()));
    let (start, next) = (base.join("start"), base.join("next"));
    std::fs::create_dir_all(&start).unwrap();
    std::fs::create_dir_all(&next).unwrap();
    let (start, next) = (start.canonicalize().unwrap(), next.canonicalize().unwrap());
    let text = |path: &Path| path.to_string_lossy().into_owned();

    let server = Server::new();
    let (client, _, _) = connect(&server);
    let (callback, seen) = events();
    let spec = SpawnSpec {
        cwd: Some(text(&start)),
        ..shell(None)
    };
    let remote = client.spawn(spec, size(80, 6), view(callback)).unwrap();
    assert_eq!(remote.info.folder, Some(text(&start)));
    assert_eq!(remote.session.remote_folder(), Some(text(&start)));

    remote
        .session
        .write(format!("cd '{}' && echo moved\n", text(&next)).into_bytes());
    wait_until("the new folder", || {
        remote.session.remote_folder() == Some(text(&next))
    });
    assert!(
        seen.lock()
            .unwrap()
            .contains(&SessionEvent::RemoteFolderChanged)
    );
    // A client attaching later starts with it.
    let (other, _, _) = connect(&server);
    let again = other.attach(remote.info.id, size(80, 6), quiet()).unwrap();
    assert_eq!(again.session.remote_folder(), Some(text(&next)));
    drop((remote, again));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_closed_session_frees_its_terminal_copy() {
    let server = Server::new();
    let hosted = server.spawn(&shell(None), size(20, 4)).unwrap();
    let (id, fanout) = (hosted.id, Arc::downgrade(&hosted.fanout));
    drop(hosted);
    server.close(id);
    // The program's output reader lets go once the hang-up ends it.
    wait_until("the fan-out to be freed", || fanout.strong_count() == 0);
}

#[test]
fn show_prints_a_session_without_attaching_or_resizing_it() {
    let server = Server::new();
    let (client, _, _) = connect(&server);
    let script = "for i in 1 2 3 4 5 6 7 8; do echo line-$i; done; exit 0";
    let remote = client
        .spawn(shell(Some(script)), size(20, 4), quiet())
        .unwrap();
    wait_until("the exit", || remote.session.has_exited());
    let id = remote.info.id;
    let (viewer, _, _) = connect(&server);
    // An exited session still shows its last screen, without the trailing empty row.
    assert_eq!(
        viewer.show(id, false).unwrap(),
        ["line-6", "line-7", "line-8"]
    );
    let all: Vec<String> = (1..=8).map(|i| format!("line-{i}")).collect();
    assert_eq!(viewer.show(id, true).unwrap(), all);
    let info = viewer.list().unwrap().remove(0);
    assert_eq!(info.size, size(20, 4));
    assert_eq!(info.clients.len(), 1);
    let err = viewer.show(id + 1, false).err().unwrap();
    assert!(
        err.to_string().contains(&format!("no session {}", id + 1)),
        "{err}"
    );
    assert!(viewer.is_connected());
}

#[test]
fn shown_text_drops_the_oldest_lines_beyond_a_frame_but_never_the_screen() {
    let lines = |texts: &[&str]| -> Vec<String> { texts.iter().map(|&t| t.into()).collect() };
    // Each line costs its length plus 4.
    let mut text = lines(&["aaaa", "bb", "c", "dd"]);
    drop_oldest_to_fit(&mut text, 2, 30);
    assert_eq!(text, lines(&["aaaa", "bb", "c", "dd"]));
    drop_oldest_to_fit(&mut text, 2, 21);
    assert_eq!(text, lines(&["bb", "c", "dd"]));
    drop_oldest_to_fit(&mut text, 2, 0);
    assert_eq!(text, lines(&["c", "dd"]));
}

#[test]
fn a_shutdown_ends_every_session_and_refuses_new_ones() {
    let server = Server::new();
    let (client, _, _) = connect(&server);
    let (callback, seen) = events();
    let remote = client
        .spawn(shell(None), size(20, 4), view(callback))
        .unwrap();
    assert!(!server.is_stopping());
    let ended = client.shutdown().unwrap();
    assert_eq!(
        ended.iter().map(|info| info.id).collect::<Vec<_>>(),
        [remote.info.id]
    );
    assert!(server.is_stopping());
    wait_until("the exit", || {
        seen.lock()
            .unwrap()
            .iter()
            .any(|event| matches!(event, SessionEvent::Exited(_)))
    });
    assert!(client.list().unwrap().is_empty());
    assert!(client.spawn(shell(None), size(20, 4), quiet()).is_err());
}

#[test]
fn a_paste_larger_than_a_frame_arrives_whole() {
    let server = Server::new();
    let (client, _cut, _reason) = connect(&server);
    let total = crate::protocol::MAX_FRAME + 1024 * 1024;
    // Raw and silent, so the pty passes every byte on and echoes none back.
    let script = format!("stty raw -echo; head -c {total} | wc -c | tr -d ' '; sleep 30");
    let remote = client
        .spawn(shell(Some(&script)), size(40, 6), quiet())
        .unwrap();
    thread::sleep(Duration::from_millis(300));
    remote.session.write(vec![b'x'; total]);
    let deadline = Instant::now() + Duration::from_secs(60);
    while !screen_contains(&remote, &total.to_string()) {
        assert!(Instant::now() < deadline, "the paste did not arrive whole");
        assert!(client.is_connected());
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn an_accepted_connection_restarts_the_idle_time() {
    let server = Server::new();
    // The first look starts the idle time.
    server.idle_for();
    thread::sleep(Duration::from_millis(100));
    assert!(server.idle_for().unwrap() >= Duration::from_millis(100));
    server.connection_accepted();
    assert!(server.idle_for().unwrap() < Duration::from_millis(50));
}

#[test]
fn a_restarted_server_does_not_give_an_earlier_ones_session_ids() {
    let (before, _, _) = connect(&Server::new());
    let old = before.spawn(shell(None), size(40, 6), quiet()).unwrap();
    let (after, _, _) = connect(&Server::new());
    let new = after.spawn(shell(None), size(40, 6), quiet()).unwrap();
    assert_ne!(old.info.id, new.info.id);
    // So the tab of the session that is gone doesn't take over the new one.
    let again = after.reattach(old.info.id, size(40, 6), quiet()).unwrap();
    assert!(again.is_none());
}

#[test]
fn a_session_in_a_folder_that_is_not_one_is_refused() {
    let (client, _, _) = connect(&Server::new());
    for folder in ["/nonexistent/agentws", "~/nonexistent-agentws"] {
        let spec = SpawnSpec {
            cwd: Some(folder.into()),
            ..shell(None)
        };
        let error = client.spawn(spec, size(40, 6), quiet()).err().unwrap();
        assert!(error.to_string().contains(folder), "{error}");
    }
    assert!(client.list().unwrap().is_empty());
}

#[test]
fn a_tilde_starts_the_session_in_the_home_folder() {
    let (client, _, _) = connect(&Server::new());
    let spec = SpawnSpec {
        cwd: Some("~".into()),
        ..shell(Some("pwd -P; read line"))
    };
    let remote = client.spawn(spec, size(80, 6), quiet()).unwrap();
    let home = std::fs::canonicalize(std::env::home_dir().unwrap()).unwrap();
    wait_until("the folder", || {
        screen_contains(&remote, home.to_str().unwrap())
    });
}
