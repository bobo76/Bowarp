use super::*;
use workspace_model::agents::{CLAUDE, COPILOT};

#[cfg(unix)]
mod unix;

#[test]
fn wsl_launch_is_named_after_its_distro() {
    let launcher = wsl_launcher(Path::new("wsl.exe"), "Ubuntu");
    let spec = launcher.spec(None, WslStart::CurrentFolder).unwrap();
    assert_eq!(spec.args, ["-d", "Ubuntu"]);
    assert_eq!(default_name(&spec), "Ubuntu");
    assert_eq!(launcher.icon, LauncherIcon::Ubuntu);
    let vpnkit = wsl_launcher(Path::new("wsl.exe"), "wsl-vpnkit");
    assert_eq!(vpnkit.icon, LauncherIcon::Linux);
}

#[test]
fn wsl_launches_start_where_the_setting_says() {
    let ubuntu = wsl_launcher(Path::new("wsl.exe"), "Ubuntu");
    let args = |cwd: &str, start| {
        let spec = ubuntu.spec(Some(cwd.into()), start).unwrap();
        assert_eq!(spec.cwd.as_deref(), Some(Path::new(cwd)));
        spec.args
    };
    let default = WslStart::default();
    assert_eq!(args(r"C:\Users\me", default), ["-d", "Ubuntu", "--cd", "~"]);
    assert_eq!(args(r"\\wsl$\Ubuntu\home\me", default), ["-d", "Ubuntu"]);
    assert_eq!(
        args(r"\\wsl$\Ubuntu\home\me", WslStart::Home),
        ["-d", "Ubuntu", "--cd", "~"]
    );
    assert_eq!(
        args(r"C:\Users\me", WslStart::CurrentFolder),
        ["-d", "Ubuntu"]
    );
    // The setting reaches new launches through `configured_spec`.
    let settings = Settings {
        wsl_start_folder: WslStart::CurrentFolder,
        ..Settings::default()
    };
    let spec = ubuntu.configured_spec(Some(r"C:\x".into()), &settings);
    assert_eq!(spec.unwrap().unwrap().args, ["-d", "Ubuntu"]);
    // Other shells get nothing.
    let git_bash = git_bash_launcher(PathBuf::from(r"C:\Git\bin\bash.exe"));
    let spec = git_bash.spec(Some(r"C:\x".into()), WslStart::Home).unwrap();
    assert_eq!(spec.args, GIT_BASH_ARGS);
}

#[test]
fn reopened_wsl_tabs_open_in_their_distro_folder() {
    let ubuntu = wsl_launcher(Path::new("wsl.exe"), "Ubuntu");
    let mut spec = ubuntu.spec(Some(r"C:\x".into()), WslStart::Home).unwrap();
    spec.cwd = Some(r"\\wsl.localhost\Ubuntu\home\me\project".into());
    reopen_in_folder(&mut spec);
    assert_eq!(spec.args, ["-d", "Ubuntu"]);
    // Back in a Windows folder it stays in the home folder.
    let mut spec = ubuntu.spec(Some(r"C:\x".into()), WslStart::Home).unwrap();
    reopen_in_folder(&mut spec);
    assert_eq!(spec.args, ["-d", "Ubuntu", "--cd", "~"]);
}

#[test]
fn remote_tabs_are_named_after_their_program_and_host() {
    let remote = |mut spec: LaunchSpec| {
        spec.host = Some("me@box".into());
        default_name(&spec)
    };
    // Not this machine's $SHELL: the server picks the shell.
    assert_eq!(remote(LaunchSpec::shell(None)), "Shell (box)");
    assert_eq!(remote(LaunchSpec::agent(CLAUDE, None)), "Claude Code (box)");
    let zsh = LaunchSpec::new(
        SessionKind::Shell,
        Some("/bin/zsh".into()),
        Vec::new(),
        None,
    );
    assert_eq!(remote(zsh), "zsh (box)");
}

#[test]
fn a_remote_host_offers_its_shell_then_the_agents() {
    let launches = remote_launches();
    let labels: Vec<_> = launches
        .iter()
        .map(|launch| launch.label.as_str())
        .collect();
    assert_eq!(labels, ["Shell", CLAUDE.label(), COPILOT.label()]);
    let kinds: Vec<_> = launches.iter().map(|launch| launch.kind).collect();
    assert_eq!(
        kinds,
        [
            SessionKind::Shell,
            SessionKind::Agent(CLAUDE),
            SessionKind::Agent(COPILOT)
        ]
    );
    for launch in &launches {
        assert_eq!(remote_label(launch.kind), launch.label);
    }
}

#[test]
fn git_bash_has_the_git_icon() {
    let launcher = git_bash_launcher(PathBuf::from(r"C:\Program Files\Git\bin\bash.exe"));
    assert_eq!(launcher.label, "Git Bash");
    assert_eq!(launcher.args, ["-i", "-l"]);
    assert_eq!(launcher.icon, LauncherIcon::GitBash);
}

#[test]
fn hides_helper_distros() {
    assert!(shows_distro("Ubuntu"));
    assert!(!shows_distro("WSL-VPNKit"));
    assert!(!shows_distro("docker-desktop"));
    assert!(!shows_distro("Docker-Desktop-Data"));
}

#[cfg(windows)]
#[test]
fn finds_git_bash_from_cmd_and_mingw_git() {
    use std::fs;

    use super::windows::git_bash_near;

    let root = std::env::temp_dir().join(format!("agentws-git-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("bin")).unwrap();
    fs::write(root.join(r"bin\bash.exe"), "").unwrap();

    let bash = Some(root.join(r"bin\bash.exe"));
    assert_eq!(git_bash_near(&root.join(r"cmd\git.exe")), bash);
    assert_eq!(git_bash_near(&root.join(r"mingw64\bin\git.exe")), bash);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn quoted_or_escaped_windows_paths_survive_agent_argument_parsing() {
    for arguments in [
        r"--settings 'C:\Users\my name\settings.json'",
        r#"--settings C:\\Users\\my\ name\\settings.json"#,
    ] {
        let settings = Settings {
            claude_args: arguments.into(),
            copilot_args: arguments.into(),
            ..Settings::default()
        };
        for kind in [SessionKind::Agent(CLAUDE), SessionKind::Agent(COPILOT)] {
            let launcher = Launcher {
                id: "agent".into(),
                label: "Agent".into(),
                kind,
                program: Some("agent".into()),
                args: Vec::new(),
                icon: LauncherIcon::Agent(COPILOT),
            };
            let spec = launcher.configured_spec(None, &settings).unwrap().unwrap();
            assert_eq!(
                spec.args,
                ["--settings", r"C:\Users\my name\settings.json"],
                "{kind:?}: {arguments}"
            );
        }
    }
}

#[test]
fn remote_launches_run_the_agent_by_name_in_the_hosts_folder() {
    let settings = Settings {
        claude_args: "--model opus".into(),
        ..Settings::default()
    };
    let claude = remote_spec(
        SessionKind::Agent(CLAUDE),
        "me@box",
        Some("/srv/app"),
        &settings,
    )
    .unwrap();
    assert_eq!(claude.host.as_deref(), Some("me@box"));
    assert_eq!(claude.kind, SessionKind::Agent(CLAUDE));
    assert_eq!(claude.program.as_deref(), Some(CLAUDE.executable()));
    assert_eq!(claude.args, ["--model", "opus"]);
    assert_eq!(claude.cwd, Some(PathBuf::from("/srv/app")));

    // The host's default shell, in its home folder.
    let shell = remote_spec(SessionKind::Shell, "box", None, &settings).unwrap();
    assert_eq!(shell.host.as_deref(), Some("box"));
    assert_eq!((shell.program, shell.cwd), (None, None));
    assert!(shell.args.is_empty());

    let broken = Settings {
        claude_args: "'unclosed".into(),
        ..Settings::default()
    };
    assert!(remote_spec(SessionKind::Agent(CLAUDE), "box", None, &broken).is_err());
}

#[test]
fn history_shell_key_prefers_the_matching_launcher() {
    let git_bash = git_bash_launcher(PathBuf::from(r"D:\Tools\PortableGit\bin\bash.exe"));
    let ubuntu = wsl_launcher(Path::new(r"C:\Windows\System32\wsl.exe"), "Ubuntu");
    let launchers = [git_bash.clone(), ubuntu.clone()];
    let none = || None;
    let key = |spec: &LaunchSpec| shell_key_with(&launchers, spec, none, true);
    assert_eq!(
        key(&git_bash.spec(None, WslStart::default()).unwrap()),
        "git-bash"
    );
    assert_eq!(
        key(&ubuntu.spec(None, WslStart::default()).unwrap()),
        "wsl:Ubuntu"
    );
    // Started in the home folder (`--cd ~`), it records under the same key.
    let home = ubuntu.spec(Some(r"C:\x".into()), WslStart::Home).unwrap();
    assert_eq!(home.args, ["-d", "Ubuntu", "--cd", "~"]);
    assert_eq!(key(&home), "wsl:Ubuntu");
    // The same bash without Git Bash's arguments is not that launcher: no `Git` folder here.
    let mut plain = git_bash.spec(None, WslStart::default()).unwrap();
    plain.args.clear();
    assert_eq!(key(&plain), "bash");
    // A restored tab whose distro is no longer listed.
    let mut debian = ubuntu.spec(None, WslStart::default()).unwrap();
    debian.args = vec!["-d".into(), "Debian".into()];
    assert_eq!(key(&debian), "wsl:Debian");
    // No program: the default shell, by the same rules.
    let spec = LaunchSpec::shell(None);
    let pwsh = || Some(r"C:\Program Files\PowerShell\7\pwsh.exe".to_string());
    assert_eq!(shell_key_with(&launchers, &spec, pwsh, true), "pwsh");
    assert_eq!(shell_key_with(&launchers, &spec, none, false), "shell");
}
