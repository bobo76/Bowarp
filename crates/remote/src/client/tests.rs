use super::*;

#[cfg(unix)]
fn over_shell(script: &str) -> io::Result<Client> {
    let mut command = Command::new("sh");
    command.args(["-c", script]);
    Client::over_command(command, None, Box::new(|_| {}))
}

#[cfg(unix)]
#[test]
fn a_silent_server_times_out() {
    let started = std::time::Instant::now();
    let err = over_shell("exec sleep 30").err().unwrap();
    assert_eq!(err.kind(), ErrorKind::TimedOut, "{err}");
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[cfg(unix)]
#[test]
fn a_process_left_holding_stderr_does_not_stall_the_error() {
    let started = std::time::Instant::now();
    let err = over_shell("sleep 30 >/dev/null & echo 'ssh: refused' >&2; exit 255")
        .err()
        .unwrap();
    assert!(err.to_string().contains("ssh: refused"), "{err}");
    assert!(started.elapsed() < Duration::from_secs(10));
}

/// A connected client without a transport: what it sends stays in the receiver.
fn offline_inner() -> (Arc<Inner>, Receiver<ClientMessage>) {
    let (outgoing, sent) = mpsc::channel();
    let inner = Arc::new(Inner {
        outgoing: Mutex::new(Some(outgoing)),
        pending: Mutex::new(HashMap::new()),
        feeds: Mutex::new(HashMap::new()),
        next_request: AtomicU32::new(1),
        connected: AtomicBool::new(true),
        child: Mutex::new(None),
    });
    (inner, sent)
}

/// What the client sends when a session's reply comes after its caller gave up.
fn sent_for_a_late_reply(kind: AttachKind) -> Vec<ClientMessage> {
    let (inner, sent) = offline_inner();
    let view = LocalView {
        id: 1,
        palette: Palette::default(),
        callback: Arc::new(|_| {}),
    };
    let info = SessionInfo {
        id: 9,
        kind: "shell".into(),
        size: TermDimensions::new(80, 24),
        title: None,
        exit: None,
        folder: None,
        clients: Vec::new(),
    };
    // The caller timed out: its receiver is gone.
    let (reply, answer) = mpsc::channel();
    drop(answer);

    inner.attached(view, reply, kind, info, &[]);

    assert!(inner.feeds.lock().unwrap().is_empty());
    sent.try_iter().collect()
}

#[test]
fn a_spawn_answered_after_its_timeout_ends_the_program_on_the_server() {
    // Nothing will ever show it: left running, it would have no tab.
    assert_eq!(
        sent_for_a_late_reply(AttachKind::Spawn),
        [ClientMessage::Close { session: 9 }]
    );
}

#[test]
fn an_attach_answered_after_its_timeout_only_detaches() {
    // The session ran before and may still be shown elsewhere or attached again.
    assert_eq!(
        sent_for_a_late_reply(AttachKind::Attach),
        [ClientMessage::Detach { session: 9 }]
    );
}

#[cfg(unix)]
#[test]
fn a_refusal_by_the_server_is_not_hidden_by_what_ssh_printed() {
    let dir = std::env::temp_dir().join(format!("agentws-refusal-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let answer = dir.join("answer");
    let mut frame = Vec::new();
    let refusal = ServerMessage::Failed {
        request: 0,
        message: "the server speaks version 1".into(),
    };
    write_frame(&mut frame, &refusal.encode()).unwrap();
    std::fs::write(&answer, frame).unwrap();
    let script = format!("echo 'Welcome to box' >&2; cat '{}'", answer.display());
    let err = over_shell(&script).err().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(err.to_string(), "the server speaks version 1");
}
