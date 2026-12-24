use super::*;
use workspace_model::AgentId;
use workspace_model::agents::COPILOT;

fn test_hooks(server: HookServer, root: PathBuf, hook_program: PathBuf) -> AgentHooks {
    let claude = AgentId::from_cli_selector("claude").unwrap();
    AgentHooks {
        server,
        hook_program,
        artifacts: HashMap::from([
            (claude, root.join("claude-settings.json")),
            (COPILOT, root.join("copilot")),
        ]),
        removed: Arc::default(),
    }
}

fn server(name: &str) -> HookServer {
    HookServer::start(
        format!("agentws-{name}-{}.sock", agent_status::now_micros()),
        |_| {},
    )
    .unwrap()
}

fn agent_spec(selector: &str) -> LaunchSpec {
    LaunchSpec::agent(AgentId::from_cli_selector(selector).unwrap(), None)
}

#[test]
fn attachments_are_provider_driven_and_keep_hooks_before_user_arguments() {
    let root =
        std::env::temp_dir().join(format!("agentws-hooks-test-{}", agent_status::now_micros()));
    fs::create_dir(&root).unwrap();
    let hooks = test_hooks(
        server("attach-test"),
        root.clone(),
        PathBuf::from("agentws-hook"),
    );
    let mut copilot = agent_spec("copilot");
    copilot.args = vec!["--mode".into(), "plan".into()];
    let attachment = hooks.attach(12, &mut copilot);
    assert_eq!(attachment.reporting, HookReporting::Supplemental);
    let plugin = root.join("copilot").join("12");
    assert!(!plugin.exists(), "written off the UI thread");
    assert_eq!(attachment.plugins.unwrap().write(&mut copilot), None);
    assert_eq!(
        copilot.args,
        ["--plugin-dir", plugin.to_str().unwrap(), "--mode", "plan"]
    );
    assert!(plugin.join("plugin.json").is_file());
    assert!(plugin.join("hooks.json").is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for path in [
            &root.join("copilot"),
            &plugin,
            &plugin.join("plugin.json"),
            &plugin.join("hooks.json"),
        ] {
            assert_eq!(fs::metadata(path).unwrap().permissions().mode() & 0o077, 0);
        }
    }
    assert!(!copilot.env.contains_key("COPILOT_HOME"));
    assert_eq!(copilot.env[SESSION_ENV], "12");
    assert_eq!(copilot.env[PIPE_ENV], hooks.server.pipe_name());
    assert_eq!(copilot.env["AGENTWS_HOOK"], "agentws-hook");

    // A shell without integration gets nothing; with it, the hooks without a launch flag.
    let mut shell = LaunchSpec::shell(None);
    assert_eq!(hooks.attach(13, &mut shell).reporting, HookReporting::None);
    assert!(shell.env.is_empty());
    shell.mark_token = Some("t0k".into());
    let attachment = hooks.attach(13, &mut shell);
    assert_eq!(attachment.reporting, HookReporting::None);
    assert_eq!(attachment.plugins.unwrap().write(&mut shell), None);
    assert!(shell.args.is_empty());
    let shell_plugin = root.join("copilot").join("13");
    assert_eq!(shell.env[SESSION_ENV], "13");
    assert_eq!(shell.env[PIPE_ENV], hooks.server.pipe_name());
    assert_eq!(shell.env["AGENTWS_HOOK"], "agentws-hook");
    assert_eq!(
        shell.env["AGENTWS_CLAUDE_SETTINGS"],
        root.join("claude-settings.json").to_str().unwrap()
    );
    assert_eq!(
        shell.env["AGENTWS_COPILOT_PLUGIN"],
        shell_plugin.to_str().unwrap()
    );
    assert!(!shell.env.contains_key(AGENT_ENV));
    assert!(shell_plugin.join("hooks.json").is_file());
    hooks.remove_session(13).unwrap().join().unwrap();
    assert!(
        !shell_plugin.exists(),
        "closing a shell tab removes its plugin"
    );

    let mut claude = agent_spec("claude");
    claude.args = vec!["--settings".into(), "user.json".into()];
    assert_eq!(
        hooks.attach(14, &mut claude).reporting,
        HookReporting::FullActivity
    );
    assert_eq!(
        claude.args,
        [
            "--settings",
            root.join("claude-settings.json").to_str().unwrap(),
            "--settings",
            "user.json"
        ]
    );
    assert_eq!(claude.env[SESSION_ENV], "14");
    assert!(!claude.env.contains_key("AGENTWS_HOOK"));

    hooks.remove_session(12).unwrap().join().unwrap();
    assert!(!plugin.exists(), "closing a tab removes its plugin");
    hooks.remove_settings();
    assert!(!root.join("copilot").exists());
    assert!(!root.join("claude-settings.json").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn failed_supplemental_attachment_reports_diagnostic_and_keeps_progress() {
    let hooks = test_hooks(
        server("fallback-test"),
        PathBuf::from("nonexistent-parent").join("plugins"),
        PathBuf::from("agentws-hook"),
    );
    let mut copilot = agent_spec("copilot");
    copilot.args = vec!["--yolo".into()];
    let plugins = hooks.attach(12, &mut copilot).plugins.unwrap();
    let warning = plugins.write(&mut copilot).unwrap();
    assert!(warning.contains("using progress"), "{warning}");
    assert_eq!(copilot.args, ["--yolo"]);
    assert_eq!(copilot.env["AGENTWS_HOOK"], "agentws-hook");

    let mut shell = LaunchSpec::shell(None);
    shell.mark_token = Some("t0k".into());
    let plugins = hooks.attach(13, &mut shell).plugins.unwrap();
    assert_eq!(plugins.write(&mut shell), None, "only logged for a shell");
    assert!(!shell.env.contains_key("AGENTWS_COPILOT_PLUGIN"));
    assert!(shell.env.contains_key("AGENTWS_CLAUDE_SETTINGS"));
}

/// A tab closed, or the app quit, while its program was starting.
#[test]
fn no_plugin_is_written_once_its_session_or_the_app_ended() {
    let root = std::env::temp_dir().join(format!(
        "agentws-late-plugin-test-{}",
        agent_status::now_micros()
    ));
    fs::create_dir(&root).unwrap();
    let hooks = test_hooks(
        server("late-plugin-test"),
        root.clone(),
        PathBuf::from("agentws-hook"),
    );
    let attach = |session| {
        let mut spec = agent_spec("copilot");
        let plugins = hooks.attach(session, &mut spec).plugins.unwrap();
        (plugins, spec)
    };
    let (closed, mut closed_spec) = attach(1);
    let (left, mut left_spec) = attach(2);
    hooks.remove_session(1).unwrap().join().unwrap();
    assert_eq!(closed.write(&mut closed_spec), None);
    assert!(!root.join("copilot").exists(), "its tab closed");
    hooks.remove_settings();
    assert_eq!(left.write(&mut left_spec), None);
    assert!(!root.join("copilot").exists(), "the app quit");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn sweeps_only_artifacts_owned_by_dead_processes() {
    let root = std::env::temp_dir().join(format!(
        "agentws-sweep-test-{}-{}",
        std::process::id(),
        agent_status::now_micros()
    ));
    fs::create_dir(&root).unwrap();
    for name in [
        "agentws-7-100-copilot",
        "agentws-8-200-copilot",
        "agentws-8-invalid-copilot",
        "agentws-0-200-copilot",
        "agentws-8-200-copilot-other",
        "unrelated",
    ] {
        fs::create_dir(root.join(name)).unwrap();
        fs::write(root.join(name).join("hooks.json"), "{}").unwrap();
    }
    let file = root.join("agentws-8-300-copilot");
    fs::write(&file, "not a directory").unwrap();
    fs::write(root.join("agentws-8-claude-settings.json"), "{}").unwrap();
    fs::write(root.join("agentws-7-claude-settings.json"), "{}").unwrap();
    fs::write(root.join("agentws-x-claude-settings.json"), "{}").unwrap();
    fs::write(root.join("agentws-8-123-claude-settings.json"), "{}").unwrap();
    fs::write(root.join("agentws-7-456-claude-settings.json"), "{}").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.join("unrelated"), root.join("agentws-8-400-copilot")).unwrap();

    sweep_stale_files(&root, |pid| pid == 7).unwrap();
    assert!(!root.join("agentws-8-200-copilot").exists());
    for name in [
        "agentws-7-100-copilot",
        "agentws-8-invalid-copilot",
        "agentws-0-200-copilot",
        "agentws-8-200-copilot-other",
        "unrelated",
    ] {
        assert!(root.join(name).join("hooks.json").is_file(), "{name}");
    }
    assert!(file.is_file());
    assert!(!root.join("agentws-8-claude-settings.json").exists());
    assert!(root.join("agentws-7-claude-settings.json").is_file());
    assert!(root.join("agentws-x-claude-settings.json").is_file());
    assert!(!root.join("agentws-8-123-claude-settings.json").exists());
    assert!(root.join("agentws-7-456-claude-settings.json").is_file());
    #[cfg(unix)]
    assert!(root.join("agentws-8-400-copilot").is_symlink());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn start_failures_explain_the_cause_and_the_fix() {
    let missing = HooksError::HookProgramMissing(PathBuf::from("/opt/bowarp/agentws-hook"));
    assert_eq!(
        missing.warning(),
        "Agent status is off: agentws-hook not found next to the app. Reinstall to fix."
    );
    let missing_exe = HooksError::HookProgramMissing(PathBuf::from("/opt/bowarp/agentws-hook.exe"));
    assert_eq!(
        missing_exe.warning(),
        "Agent status is off: agentws-hook.exe not found next to the app. Reinstall to fix.",
        "the real file name, no folder"
    );
    let denied = || io::Error::from(io::ErrorKind::PermissionDenied);
    assert_eq!(
        HooksError::Server(denied()).warning(),
        format!(
            "Agent status is off: could not start the status listener ({}). Restart the app to \
             retry.",
            denied()
        )
    );
    let path = PathBuf::from("/run/user/1000/agentws-7-claude-settings.json");
    assert_eq!(
        HooksError::SettingsWrite {
            path: path.clone(),
            error: denied(),
        }
        .warning(),
        format!(
            "Agent status is off: could not write {} ({}).",
            path.display(),
            denied()
        )
    );
    assert_eq!(
        HooksError::Other(io::Error::other("no current exe")).warning(),
        "Agent status is off: no current exe."
    );
}

#[cfg(unix)]
#[test]
fn an_existing_folder_is_used_only_when_it_is_ours_alone() {
    use std::os::unix::fs::PermissionsExt;

    let root = std::env::temp_dir().join(format!(
        "agentws-private-dir-test-{}-{}",
        std::process::id(),
        agent_status::now_micros()
    ));
    fs::create_dir(&root).unwrap();
    let ours = root.join("ours");
    create_private_dir(&ours).unwrap();
    // Made already: still fine.
    create_private_dir(&ours).unwrap();

    let open = root.join("open");
    fs::create_dir(&open).unwrap();
    fs::set_permissions(&open, fs::Permissions::from_mode(0o777)).unwrap();
    let err = create_private_dir(&open).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);

    let link = root.join("link");
    std::os::unix::fs::symlink(&ours, &link).unwrap();
    assert!(create_private_dir(&link).is_err());
    let file = root.join("file");
    fs::write(&file, "").unwrap();
    assert!(create_private_dir(&file).is_err());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn pipe_names_are_not_guessable_from_the_pid() {
    let (a, b) = (default_pipe_name(), default_pipe_name());
    assert_ne!(a, b);
    assert!(
        a.starts_with(&format!("agentws-{}-", std::process::id())),
        "{a}"
    );
}
