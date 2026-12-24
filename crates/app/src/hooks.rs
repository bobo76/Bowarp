use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use agent_status::{AGENT_ENV, HookMessage, HookServer, PIPE_ENV, SESSION_ENV, default_pipe_name};
use term_core::LaunchSpec;
use workspace_model::agents::HOOK_PROGRAM_ENV;
use workspace_model::{ActivityPolicy, AgentId, HookArtifactKind, agents};

use crate::processes;

/// Hook binary installed next to the app executable.
const HOOK_PROGRAM: &str = "agentws-hook";
/// Why the status hooks could not start.
#[derive(Debug)]
pub enum HooksError {
    /// The hook program is not installed next to the app executable (its expected path).
    HookProgramMissing(PathBuf),
    /// The socket or named pipe the hooks report to could not be opened.
    Server(io::Error),
    /// An agent's hook artifact could not be written.
    SettingsWrite { path: PathBuf, error: io::Error },
    /// Anything else, e.g. the app's own path could not be read.
    Other(io::Error),
}

impl HooksError {
    /// The warning the user sees: the cause and, where there is one, the fix.
    pub fn warning(&self) -> String {
        let cause = match self {
            Self::HookProgramMissing(path) => {
                let name = path
                    .file_name()
                    .map_or(HOOK_PROGRAM.into(), |name| name.to_string_lossy());
                format!("{name} not found next to the app. Reinstall to fix.")
            }
            Self::Server(error) => {
                format!("could not start the status listener ({error}). Restart the app to retry.")
            }
            Self::SettingsWrite { path, error } => {
                format!("could not write {} ({error}).", path.display())
            }
            Self::Other(error) => format!("{error}."),
        };
        format!("Agent status is off: {cause}")
    }
}

impl fmt::Display for HooksError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HookProgramMissing(path) => write!(f, "{} not found", path.display()),
            Self::Server(error) | Self::Other(error) => error.fmt(f),
            Self::SettingsWrite { path, error } => write!(f, "{}: {error}", path.display()),
        }
    }
}

/// Receives status and mode reports from registered agent integrations.
pub struct AgentHooks {
    server: HookServer,
    hook_program: PathBuf,
    artifacts: HashMap<AgentId, PathBuf>,
    /// Held while plugin folders are written or removed, so neither on the UI thread.
    removed: Arc<Mutex<RemovedPlugins>>,
}

/// The sessions whose plugin folders are gone for good: one still starting must not write its
/// own after that.
#[derive(Default)]
struct RemovedPlugins {
    sessions: HashSet<u64>,
    /// The app is quitting.
    all: bool,
}

#[derive(Default)]
pub struct HookAttachment {
    pub reporting: HookReporting,
    /// The plugin folders the launch now names, to write before its program starts.
    pub plugins: Option<PluginFiles>,
}

/// A session's plugin folders, one per agent that takes one, not written yet.
pub struct PluginFiles {
    session: u64,
    hook_program: PathBuf,
    /// Each agent's folder of plugins, which holds one per session.
    roots: Vec<(AgentId, PathBuf)>,
    removed: Arc<Mutex<RemovedPlugins>>,
}

impl PluginFiles {
    /// Write the folders, off the UI thread (the disk may be slow); nothing once the session
    /// was removed. `spec` starts without a folder that can't be written; in an agent's tab
    /// the returned warning says so.
    pub fn write(&self, spec: &mut LaunchSpec) -> Option<String> {
        let removed = self.removed.lock().unwrap_or_else(PoisonError::into_inner);
        if removed.all || removed.sessions.contains(&self.session) {
            return None;
        }
        let mut warning = None;
        for (agent, root) in &self.roots {
            let Err(error) = self.write_plugin(*agent, root) else {
                continue;
            };
            remove_artifact(&root.join(self.session.to_string()));
            if spec.kind.agent().is_none() {
                spec.env.remove(agent.hook_artifact_plan().shell_env);
                log::warn!("{} hooks unavailable in shells: {error}", agent.label());
                continue;
            }
            // The launch flag and the folder, which `attach` put first.
            spec.args.drain(..2);
            warning = Some(format!(
                "{} hooks unavailable; using progress: {error}",
                agent.label()
            ));
        }
        warning
    }

    fn write_plugin(&self, agent: AgentId, root: &Path) -> io::Result<()> {
        create_private_dir(root)?;
        let plugin = root.join(self.session.to_string());
        create_private_dir(&plugin)?;
        for file in agent.hook_artifact(&self.hook_program)? {
            write_private(&plugin.join(file.name), file.contents.as_bytes())?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HookReporting {
    #[default]
    None,
    FullActivity,
    Supplemental,
}

impl HookAttachment {
    pub fn reports_full_activity(&self) -> bool {
        self.reporting == HookReporting::FullActivity
    }
}

impl AgentHooks {
    /// Start the hook server and write the settings. `on_message` runs on a server thread.
    pub fn start(
        on_message: impl Fn(HookMessage) + Send + Sync + 'static,
    ) -> Result<Self, HooksError> {
        let hook_program = std::env::current_exe()
            .map_err(HooksError::Other)?
            .with_file_name(HOOK_PROGRAM)
            .with_extension(std::env::consts::EXE_EXTENSION);
        if !hook_program.is_file() {
            return Err(HooksError::HookProgramMissing(hook_program));
        }
        let server =
            HookServer::start(default_pipe_name(), on_message).map_err(HooksError::Server)?;
        let settings_dir = settings_dir();
        if let Err(error) = sweep_stale_files(&settings_dir, processes::is_running) {
            log::warn!("could not sweep stale agent hook artifacts: {error}");
        }
        let mut artifacts = HashMap::new();
        for agent in agents() {
            let artifact_path = artifact_path(&settings_dir, agent);
            if agent.hook_artifact_kind() == HookArtifactKind::SettingsFile {
                let files = agent
                    .hook_artifact(&hook_program)
                    .map_err(HooksError::Other)?;
                let [file] = files.as_slice() else {
                    return Err(HooksError::Other(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("{} settings must be one file", agent.label()),
                    )));
                };
                if let Err(error) = write_private(&artifact_path, file.contents.as_bytes()) {
                    return Err(HooksError::SettingsWrite {
                        path: artifact_path,
                        error,
                    });
                }
            }
            artifacts.insert(agent, artifact_path);
        }
        Ok(Self {
            server,
            hook_program,
            artifacts,
            removed: Arc::default(),
        })
    }

    /// Attach the provider's declared reporting artifact without changing user arguments. A
    /// shell with integration (attach that first) gets every agent's hooks in its environment
    /// instead ([`Self::attach_shell`]). Writes nothing: see [`HookAttachment::plugins`].
    pub fn attach(&self, session: u64, spec: &mut LaunchSpec) -> HookAttachment {
        let Some(agent) = spec.kind.agent() else {
            if spec.mark_token.is_none() {
                return HookAttachment::default();
            }
            self.attach_shell(session, spec);
            return HookAttachment {
                reporting: HookReporting::None,
                plugins: self.plugin_files(session, self.artifacts.keys().copied()),
            };
        };
        spec.env.insert(SESSION_ENV.into(), session.to_string());
        spec.env
            .insert(AGENT_ENV.into(), agent.cli_selector().into());
        spec.env
            .insert(PIPE_ENV.into(), self.server.pipe_name().into());
        if let Some(name) = agent.mode().and_then(|mode| mode.hook_program_env) {
            spec.env.insert(
                name.into(),
                self.hook_program.to_string_lossy().into_owned(),
            );
        }
        spec.args.splice(
            0..0,
            [
                agent.hook_artifact_plan().launch_flag.into(),
                self.artifact(agent, session),
            ],
        );
        let reporting = match agent.activity() {
            ActivityPolicy::FullHooks => HookReporting::FullActivity,
            ActivityPolicy::ProgressWithAttentionHooks => HookReporting::Supplemental,
        };
        HookAttachment {
            reporting,
            plugins: self.plugin_files(session, [agent]),
        }
    }

    /// What an agent tab gets, without the launch flag: the session, the socket, the hook
    /// program and each agent's artifact path in its own variable (`shell_env`), for an agent
    /// started at the prompt to run in place (its `N` mark). No agent variable: the hook program
    /// reads the event name leniently.
    fn attach_shell(&self, session: u64, spec: &mut LaunchSpec) {
        spec.env.insert(SESSION_ENV.into(), session.to_string());
        spec.env
            .insert(PIPE_ENV.into(), self.server.pipe_name().into());
        spec.env.insert(
            HOOK_PROGRAM_ENV.into(),
            self.hook_program.to_string_lossy().into_owned(),
        );
        for &agent in self.artifacts.keys() {
            spec.env.insert(
                agent.hook_artifact_plan().shell_env.into(),
                self.artifact(agent, session),
            );
        }
    }

    /// Where the agent's hook artifact for `session` is: the shared settings file, or the
    /// session's own plugin folder.
    fn artifact(&self, agent: AgentId, session: u64) -> String {
        let path = &self.artifacts[&agent];
        match agent.hook_artifact_kind() {
            HookArtifactKind::SettingsFile => path.to_string_lossy().into_owned(),
            HookArtifactKind::PluginDirectory => {
                let plugin = path.join(session.to_string());
                plugin.to_string_lossy().into_owned()
            }
        }
    }

    /// The plugin folders `session` needs for `agents`, if any.
    fn plugin_files(
        &self,
        session: u64,
        agents: impl IntoIterator<Item = AgentId>,
    ) -> Option<PluginFiles> {
        let roots: Vec<_> = agents
            .into_iter()
            .filter(|agent| agent.hook_artifact_kind() == HookArtifactKind::PluginDirectory)
            .map(|agent| (agent, self.artifacts[&agent].clone()))
            .collect();
        (!roots.is_empty()).then(|| PluginFiles {
            session,
            hook_program: self.hook_program.clone(),
            roots,
            removed: self.removed.clone(),
        })
    }

    /// Remove a session's plugin after its process exits or its tab closes, on a thread of its
    /// own: this runs on the UI thread, and the folder may be slow. Nothing waits for it:
    /// session ids are never reused, also after a failed start. `None` (the folder is left)
    /// when no thread could start.
    pub fn remove_session(&self, session: u64) -> Option<thread::JoinHandle<()>> {
        let plugins: Vec<PathBuf> = self
            .artifacts
            .iter()
            .filter(|(agent, _)| agent.hook_artifact_kind() == HookArtifactKind::PluginDirectory)
            .map(|(_, path)| path.join(session.to_string()))
            .collect();
        let removed = self.removed.clone();
        thread::Builder::new()
            .name("agentws-remove-plugin".into())
            .spawn(move || {
                let mut removed = removed.lock().unwrap_or_else(PoisonError::into_inner);
                removed.sessions.insert(session);
                plugins.iter().for_each(|plugin| remove_artifact(plugin));
            })
            .inspect_err(|err| log::warn!("no thread to remove plugin directory: {err}"))
            .ok()
    }

    /// Delete the app-owned settings and plugins when all sessions are shutting down.
    pub fn remove_settings(&self) {
        let mut removed = self.removed.lock().unwrap_or_else(PoisonError::into_inner);
        removed.all = true;
        for (agent, path) in &self.artifacts {
            match agent.hook_artifact_kind() {
                HookArtifactKind::PluginDirectory => remove_artifact(path),
                HookArtifactKind::SettingsFile => {
                    if let Err(error) = fs::remove_file(path)
                        && error.kind() != io::ErrorKind::NotFound
                    {
                        log::warn!("could not remove agent hook settings: {error}");
                    }
                }
            }
        }
    }
}

fn artifact_path(dir: &Path, agent: AgentId) -> PathBuf {
    let plan = agent.hook_artifact_plan();
    let name = match plan.kind {
        // The pid tells stale files apart; the random tag keeps another user from creating
        // the name first (the folder may be the shared temp directory).
        HookArtifactKind::SettingsFile | HookArtifactKind::PluginDirectory => format!(
            "agentws-{}-{}{suffix}",
            std::process::id(),
            agent_status::random_tag(),
            suffix = plan.resource_suffix
        ),
    };
    dir.join(name)
}

fn remove_artifact(path: &Path) {
    if let Err(error) = fs::remove_dir_all(path)
        && error.kind() != io::ErrorKind::NotFound
    {
        log::warn!("could not remove agent hook artifact: {error}");
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OwnedEntry {
    pid: u32,
    kind: HookArtifactKind,
}

fn owned_entry(name: &str) -> Option<OwnedEntry> {
    let name = name.strip_prefix("agentws-")?;
    let valid_pid = |pid: &str| pid.parse::<u32>().ok().filter(|pid| *pid != 0);
    agents().find_map(|agent| {
        let plan = agent.hook_artifact_plan();
        match plan.kind {
            // `<pid>-<tag>`, or `<pid>` as older versions named it.
            HookArtifactKind::SettingsFile => {
                let rest = name.strip_suffix(plan.resource_suffix)?;
                let pid = match rest.split_once('-') {
                    Some((pid, tag)) => tag.parse::<u64>().ok().map(|_| pid)?,
                    None => rest,
                };
                valid_pid(pid).map(|pid| OwnedEntry {
                    pid,
                    kind: HookArtifactKind::SettingsFile,
                })
            }
            HookArtifactKind::PluginDirectory => {
                let (pid, timestamp) = name.strip_suffix(plan.resource_suffix)?.split_once('-')?;
                timestamp.parse::<u64>().ok()?;
                valid_pid(pid).map(|pid| OwnedEntry {
                    pid,
                    kind: HookArtifactKind::PluginDirectory,
                })
            }
        }
    })
}

/// Remove the hook artifacts of instances that are gone (crashed). An entry that can't be
/// read is skipped: the others are still swept.
fn sweep_stale_files(dir: &Path, is_running: impl Fn(u32) -> bool) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let Ok(entry) = entry else {
            continue;
        };
        let Some(owned) = entry.file_name().to_str().and_then(owned_entry) else {
            continue;
        };
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let expected_type = match owned.kind {
            HookArtifactKind::PluginDirectory => file_type.is_dir(),
            HookArtifactKind::SettingsFile => file_type.is_file(),
        };
        if !expected_type || is_running(owned.pid) {
            continue;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            // The fallback runtime directory can be shared with other users.
            let ours = entry
                .metadata()
                .is_ok_and(|metadata| metadata.uid() == processes::effective_uid());
            if !ours {
                continue;
            }
        }
        match owned.kind {
            HookArtifactKind::PluginDirectory => remove_artifact(&entry.path()),
            HookArtifactKind::SettingsFile => {
                if let Err(error) = fs::remove_file(entry.path()) {
                    log::warn!("could not remove stale agent settings: {error}");
                }
            }
        }
    }
    Ok(())
}

fn create_private_dir(path: &Path) -> io::Result<()> {
    let builder = fs::DirBuilder::new();
    #[cfg(unix)]
    let mut builder = builder;
    #[cfg(unix)]
    builder.mode(0o700);
    match builder.create(path) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => check_private_dir(path),
        result => result,
    }
}

/// An existing `path` is fit to hold our hook files: a real folder (not a link to one) that
/// only we can write to. In a shared temp directory, another user could have made it first.
fn check_private_dir(path: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} exists and is not a folder", path.display()),
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let others_write = metadata.permissions().mode() & 0o022 != 0;
        if metadata.uid() != processes::effective_uid() || others_write {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!(
                    "{} belongs to another user or is writable by others",
                    path.display()
                ),
            ));
        }
    }
    Ok(())
}

/// The per-user runtime directory when there is one, else the shared temp directory.
fn settings_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir())
        .unwrap_or_else(std::env::temp_dir)
}

/// Write a new file only the user can read. A leftover file from a crashed run with the same pid
/// is replaced; one owned by another user cannot be removed, so creating the file fails.
fn write_private(path: &Path, contents: &[u8]) -> io::Result<()> {
    let _ = fs::remove_file(path);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    options.open(path)?.write_all(contents)
}

#[cfg(test)]
mod tests;
