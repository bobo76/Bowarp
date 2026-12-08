//! Shell integration: bash, zsh and PowerShell tabs start with a small script that loads the
//! user's own startup files and then marks the prompt with OSC 133 (`term_core::PromptInput`),
//! which the command history, the Running status and (off Linux) the shell's folder need. Each
//! session gets a random token in `AGENTWS_MARK_TOKEN`, which the script reads (and removes
//! from the environment) and puts in every mark, so marks printed by programs are ignored. The
//! scripts are written to `shell-integration/` in the config folder at the first launch;
//! nothing is written to the user's own files. cmd.exe has no hooks: its `PROMPT` reports the
//! folder (`D` with `path=`) and puts it in the title. A WSL distro whose login shell is bash
//! gets the bash script (its token passed through `WSLENV`). bash, zsh and PowerShell (and WSL)
//! also get `AGENTWS_TYPED_AGENTS`: `1` defines the `claude` and `copilot` functions (agent
//! status for agents typed at the prompt), anything else leaves those names alone. fish, other
//! WSL shells and shells started with arguments (except Git Bash's login shell and
//! `wsl -d <distro>`, with or without `--cd ~`) run unchanged.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use term_core::{LaunchSpec, SessionKind};
use workspace_model::file_tree::without_wsl_home_args;
use workspace_model::new_mark_token;

use crate::launcher::WSL_DISTRO_FLAG;
use crate::window_bounds::config_file;

const BASH_SCRIPT: &str = include_str!("../shell-integration/agentws.bash");
const ZSH_ENV: &str = include_str!("../shell-integration/zsh/.zshenv");
const PWSH_SCRIPT: &str = include_str!("../shell-integration/agentws.ps1");
const AGENTS_SCRIPT: &str = include_str!("../shell-integration/agentws-agents.sh");

const BASH_FILE: &str = "agentws.bash";
const ZSH_DIR: &str = "zsh";
const PWSH_FILE: &str = "agentws.ps1";
/// The `claude` and `copilot` functions, sourced by the bash and zsh scripts from their folder.
const AGENTS_FILE: &str = "agentws-agents.sh";
/// zsh reads its startup files from `$ZDOTDIR`.
const ZSH_DIR_ENV: &str = "ZDOTDIR";
/// The user's own `ZDOTDIR`, for the injected `.zshenv` (unset: `$HOME`).
const USER_ZDOTDIR_ENV: &str = "AGENTWS_USER_ZDOTDIR";
const MARK_TOKEN_ENV: &str = "AGENTWS_MARK_TOKEN";
/// `1` when the bash, zsh and PowerShell scripts define the `claude` and `copilot` functions
/// (read and removed by the script, like the token).
const TYPED_AGENTS_ENV: &str = "AGENTWS_TYPED_AGENTS";
/// The file the zsh and PowerShell scripts' hidden cd key binding reads the folder from.
pub const CD_FILE_ENV: &str = "AGENTWS_CD_FILE";
/// The folder holding those files, one per session, named after its token.
const CD_DIR: &str = "cd";
/// Arguments of the one launch that has some and still gets a script: Git Bash's login shell.
const BASH_LOGIN_ARGS: [&str; 2] = ["-i", "-l"];
/// Tells the bash script to load the login files, since a login shell ignores `--rcfile`.
const BASH_LOGIN_ENV: &str = "AGENTWS_BASH_LOGIN";
/// cmd.exe's prompt, read from this variable; `$P$G` (folder and `>`) when unset.
const CMD_PROMPT_ENV: &str = "PROMPT";
const CMD_DEFAULT_PROMPT: &str = "$P$G";
/// The variables Windows hands to WSL processes.
const WSL_ENV: &str = "WSLENV";
/// Run inside the distro with the bash script's Windows path as `$1`: bash, as the login shell
/// it would have been, loading the script; any other login shell unchanged.
const WSL_LAUNCH: &str = concat!(
    r#"shell=$(getent passwd "$(id -un)" | cut -d: -f7); "#,
    r#"case "${shell##*/}" in bash) "#,
    r#"AGENTWS_BASH_LOGIN=1 exec "$shell" --rcfile "$(wslpath -u "$1")" -i;; esac; "#,
    r#"unset AGENTWS_MARK_TOKEN AGENTWS_TYPED_AGENTS; exec "${shell:-/bin/sh}" -l"#,
);
/// Files earlier versions wrote, and the completion cache zsh wrote next to them.
const STALE_FILES: [&str; 3] = ["zsh/.zprofile", "zsh/.zshrc", "zsh/.zcompdump"];

/// The shells that get a script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shell {
    Bash,
    Zsh,
    Pwsh,
    Cmd,
    Wsl,
}

impl Shell {
    fn of_program(program: &str) -> Option<Self> {
        // Either separator: Windows paths are recognized on any platform.
        let name = program.rsplit(['/', '\\']).next()?.to_ascii_lowercase();
        match name.strip_suffix(".exe").unwrap_or(&name) {
            "bash" => Some(Self::Bash),
            "zsh" => Some(Self::Zsh),
            "pwsh" | "powershell" => Some(Self::Pwsh),
            "cmd" => Some(Self::Cmd),
            "wsl" => Some(Self::Wsl),
            _ => None,
        }
    }
}

/// Make a shell launch load the integration script, with the `claude` and `copilot` functions
/// when `typed_agents` is on. Other launches, shells started with their own arguments, and
/// launches when the scripts could not be written are left unchanged; returns whether the
/// script was attached.
pub fn attach(spec: &mut LaunchSpec, typed_agents: bool) -> bool {
    let Some((shell, program)) = target(spec) else {
        return false;
    };
    let Some(dir) = scripts_dir() else {
        return false;
    };
    let token = new_mark_token();
    shell.configure(spec, dir, &token, typed_agents);
    if shell.has_hidden_cd() {
        let file = dir.join(CD_DIR).join(&token);
        spec.env
            .insert(CD_FILE_ENV.into(), file.to_string_lossy().into_owned());
    }
    spec.env.insert(MARK_TOKEN_ENV.into(), token.clone());
    spec.mark_token = Some(token);
    spec.program = Some(program);
    true
}

impl Shell {
    fn has_hidden_cd(self) -> bool {
        // bash cannot redraw its prompt from a key binding (`bind -x`), so it gets a typed cd.
        matches!(self, Self::Zsh | Self::Pwsh)
    }

    fn has_agent_functions(self) -> bool {
        // cmd.exe has no functions; WSL starts the bash script.
        !matches!(self, Self::Cmd)
    }

    fn configure(self, spec: &mut LaunchSpec, dir: &Path, token: &str, typed_agents: bool) {
        if self.has_agent_functions() {
            let flag = if typed_agents { "1" } else { "0" };
            spec.env.insert(TYPED_AGENTS_ENV.into(), flag.into());
        }
        match self {
            Shell::Bash => {
                let login = !spec.args.is_empty();
                spec.args = vec![
                    "--rcfile".into(),
                    dir.join(BASH_FILE).to_string_lossy().into_owned(),
                ];
                if login {
                    spec.args.push("-i".into());
                    spec.env.insert(BASH_LOGIN_ENV.into(), "1".into());
                }
            }
            Shell::Zsh => {
                if let Ok(user_zdotdir) = std::env::var(ZSH_DIR_ENV) {
                    spec.env.insert(USER_ZDOTDIR_ENV.into(), user_zdotdir);
                }
                spec.env.insert(
                    ZSH_DIR_ENV.into(),
                    dir.join(ZSH_DIR).to_string_lossy().into_owned(),
                );
            }
            Shell::Pwsh => {
                let script = dir.join(PWSH_FILE).to_string_lossy().into_owned();
                spec.args = vec![
                    "-NoExit".into(),
                    "-Command".into(),
                    powershell_load(&script),
                ];
            }
            Shell::Cmd => {
                let prompt = std::env::var(CMD_PROMPT_ENV)
                    .ok()
                    .filter(|prompt| !prompt.is_empty());
                spec.env.insert(
                    CMD_PROMPT_ENV.into(),
                    cmd_prompt(token, prompt.as_deref().unwrap_or(CMD_DEFAULT_PROMPT)),
                );
            }
            Shell::Wsl => {
                let script = dir.join(BASH_FILE).to_string_lossy().into_owned();
                spec.args.extend(
                    ["-e", "sh", "-c", WSL_LAUNCH, "sh", script.as_str()].map(String::from),
                );
                let names = std::env::var(WSL_ENV).unwrap_or_default();
                spec.env.insert(WSL_ENV.into(), wsl_env(&names));
            }
        }
    }
}

/// `WSLENV` (the user's `names`, possibly empty) with the variables the bash script reads.
fn wsl_env(names: &str) -> String {
    let ours = format!("{MARK_TOKEN_ENV}:{TYPED_AGENTS_ENV}");
    if names.is_empty() {
        ours
    } else {
        format!("{names}:{ours}")
    }
}

/// The shell a launch runs and its program, when it gets a script.
fn target(spec: &LaunchSpec) -> Option<(Shell, String)> {
    if spec.kind != SessionKind::Shell {
        return None;
    }
    // Without a program alacritty starts the login shell (`$SHELL` here) on Unix, PowerShell
    // on Windows.
    let program = match &spec.program {
        Some(program) => program.clone(),
        None if cfg!(unix) => std::env::var("SHELL")
            .ok()
            .filter(|shell| !shell.is_empty())?,
        None => return None,
    };
    let shell = Shell::of_program(&program)?;
    let plain_args = spec.args.is_empty()
        || match shell {
            Shell::Bash => spec.args == BASH_LOGIN_ARGS,
            Shell::Wsl => plain_wsl_args(&spec.args),
            _ => false,
        };
    plain_args.then_some((shell, program))
}

/// Whether `args` only pick the distro (`-d <distro>`) and maybe the home folder
/// (`--cd ~`): the shell is the distro's login shell.
fn plain_wsl_args(args: &[String]) -> bool {
    let args = without_wsl_home_args(args);
    args.is_empty() || (args.len() == 2 && args[0] == WSL_DISTRO_FLAG)
}

/// cmd.exe's `PROMPT`: a `D` mark with the folder (`$P`), the folder as the title, then
/// `prompt` itself. `$e` is ESC, and `$e\` ends a sequence.
fn cmd_prompt(token: &str, prompt: &str) -> String {
    format!(r"$e]133;D;aw={token};path=$P$e\$e]0;$P$e\{prompt}")
}

/// The `-Command` that loads `script`. Its text runs as a script block rather than as a
/// script file, which the default execution policy of Windows PowerShell (Restricted) blocks.
fn powershell_load(script: &str) -> String {
    format!(
        ". ([ScriptBlock]::Create([IO.File]::ReadAllText({})))",
        powershell_quote(script)
    )
}

/// `text` as a PowerShell single-quoted string.
fn powershell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// What the user must be told when the scripts can't be written (shell tabs then start
/// without them), `None` when they are written. Writes them if no shell tab has yet.
pub fn scripts_warning() -> Option<String> {
    scripts().as_ref().err().cloned()
}

/// The folder holding the scripts, written once per run; `None` (no integration) when it
/// cannot be written.
fn scripts_dir() -> Option<&'static Path> {
    scripts().as_deref().ok()
}

fn scripts() -> &'static Result<PathBuf, String> {
    static DIR: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    DIR.get_or_init(|| prepare_scripts(config_file("shell-integration")))
}

/// Write the scripts to `dir` (`None`: there is no config folder): the folder, or what the user
/// must be told when they can't be written.
fn prepare_scripts(dir: Option<PathBuf>) -> Result<PathBuf, String> {
    let dir = dir.ok_or_else(|| scripts_failure("the settings folder", "no home folder"))?;
    write_scripts(&dir).map(|()| dir.clone()).map_err(|err| {
        let message = scripts_failure(&dir.display().to_string(), &err.to_string());
        log::warn!("{message}");
        message
    })
}

fn scripts_failure(folder: &str, err: &str) -> String {
    format!(
        "Shell integration is off: can't write {folder} ({err}). Shell tabs keep no command \
         history and show no Running status until the app restarts."
    )
}

fn write_scripts(dir: &Path) -> io::Result<()> {
    let files = [
        (BASH_FILE, BASH_SCRIPT),
        ("zsh/.zshenv", ZSH_ENV),
        (PWSH_FILE, PWSH_SCRIPT),
        (AGENTS_FILE, AGENTS_SCRIPT),
    ];
    fs::create_dir_all(dir.join(ZSH_DIR))?;
    fs::create_dir_all(dir.join(CD_DIR))?;
    for name in STALE_FILES {
        let _ = fs::remove_file(dir.join(name));
    }
    for (name, contents) in files {
        let path = dir.join(name);
        // Leave an up-to-date file alone: a running shell may be reading it.
        if fs::read_to_string(&path).is_ok_and(|current| current == contents) {
            continue;
        }
        replace_file(&path, contents)?;
    }
    Ok(())
}

/// Write `contents` to `path` through a temporary file renamed over it, so a shell that
/// another instance starts meanwhile never sources a half-written script. Where the rename
/// can't replace the file (open in a shell on Windows), it is written in place.
fn replace_file(path: &Path, contents: &str) -> io::Result<()> {
    let mut temp = path.as_os_str().to_owned();
    temp.push(format!(".{}.tmp", std::process::id()));
    let temp = PathBuf::from(temp);
    let renamed = fs::write(&temp, contents).and_then(|()| fs::rename(&temp, path));
    if renamed.is_ok() {
        return Ok(());
    }
    let _ = fs::remove_file(&temp);
    fs::write(path, contents)
}

#[cfg(test)]
mod tests;
