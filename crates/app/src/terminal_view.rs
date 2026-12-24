mod agent_tracker;
mod clipboard_notice;
mod context_menu;
mod link_hover;
mod paste;
mod pointer;
mod program_start;
mod remote;
mod rerun;
mod restart;
mod resume;
mod search;

use std::borrow::Cow;
use std::fs;
use std::io;
use std::mem;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use agent_status::{
    AgentEvent, AgentMode, AgentModeState, AgentReport, AgentState, AgentStatus, WaitReason,
};

use agentws_remote::LocalView;
use futures::StreamExt;
use futures::channel::{mpsc, oneshot};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Action, AnyElement, App, AppContext, Bounds, ClipboardItem, Context, CursorStyle, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyBinding, KeyDownEvent, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    NoAction, ParentElement, Pixels, Point, Render, Styled, Task, UTF16Selection, Window, actions,
    div, size,
};
use term_core::alacritty_terminal::grid::Scroll;
use term_core::alacritty_terminal::term::TermMode;
use term_core::{
    EventCallback, ExecutedCommand, LaunchSpec, Palette, Session, SessionEvent, SessionKind,
    TermDimensions, TerminalSearch,
};
use workspace_model::file_tree::{self, ShellSyntax, TypeError, cd_command};
use workspace_model::{
    ActivityPolicy, AgentActivity, AgentId, BusyReason, COMMAND_LABEL_CHARS, ClipboardGuard,
    Conversation, InPlaceAgent, Leftover, Location, ProgressState, RUNNING_AFTER, RunEnd,
    RunEndOutcome, RunningBadge, Shortcut, Subagent, SubagentEvent, Subagents, TabActivity,
    TabAtEnd, WorkspaceFeatures, agents, command_label, running_badge, shows_exit_toast,
};

use self::agent_tracker::AgentTracker;
use self::context_menu::TerminalMenu;
use self::link_hover::LinkHover;
use self::pointer::PointerState;
pub use self::program_start::{ProgramStart, StartOutcome};
use self::program_start::{StartProgram, Starting};
use self::remote::Disconnect;
pub use self::remote::RemoteAction;
use self::rerun::PendingRestart;
pub use self::rerun::RunningCommandChanged;
pub use self::restart::RestartTab;
pub use self::resume::{ResumeConversation, ResumeFailed};
use crate::file_viewer::FilePlace;
use crate::history;
use crate::history_popup::HistoryPopup;
use crate::hooks::PluginFiles;
use crate::keymap;
use crate::keys;
use crate::launcher;
use crate::remote_hosts;
use crate::scrollbar::{self, ScrollbarLayout, ScrollbarState};
use crate::settings_file::{self, AppSettings};
use crate::shell_integration;
use crate::shortcuts::{self, ALLOW_CLIPBOARD_KEY, DENY_CLIPBOARD_KEY};
use crate::sidebar::TabStatus;
use crate::terminal_element::{TerminalElement, to_hsla};
use crate::terminal_size;
use crate::workspace_view::CloseTab;

pub(crate) const KEY_CONTEXT: &str = "Terminal";

/// How long after its last output a session without status hooks still counts as active.
const ACTIVITY_WINDOW: Duration = Duration::from_secs(2);

/// Keys bound by the window root (focus traversal, copy) that terminal programs need:
/// Tab for completion, Shift+Tab for mode cycling, Ctrl+C for interrupt.
const PASSTHROUGH_KEYS: &[&str] = &["tab", "shift-tab", "ctrl-c"];

actions!(
    terminal,
    [
        Copy,
        CopyOrSend,
        Paste,
        PasteOrSend,
        Find,
        CloseFind,
        SelectAll,
        ClearScrollback,
        AllowClipboard,
        DenyClipboard
    ]
);

pub fn init(cx: &mut App) {
    cx.bind_keys(
        PASSTHROUGH_KEYS
            .iter()
            .map(|key| KeyBinding::new(key, NoAction, Some(KEY_CONTEXT))),
    );
    keymap::add_defaults(cx, default_bindings());
}

/// Terminal shortcuts. Bindings match before `on_key_down`, so these keys only reach the
/// program when their action propagates (`CopyOrSend`, `PasteOrSend` with nothing to do).
/// The settings file's `"keybindings"` change them (see `keymap`). The clipboard keys only
/// act while a write waits for an answer.
fn default_bindings() -> Vec<Shortcut> {
    let bind =
        |keys: &str, action: &dyn Action| Shortcut::new(keys, action.name(), Some(KEY_CONTEXT));
    vec![
        bind("ctrl-shift-c", &Copy),
        bind("ctrl-insert", &CopyOrSend),
        bind("ctrl-shift-v", &Paste),
        bind("shift-insert", &Paste),
        bind("ctrl-v", &PasteOrSend),
        bind("ctrl-shift-f", &Find),
        bind("escape", &CloseFind),
        bind(
            &format!("ctrl-shift-{ALLOW_CLIPBOARD_KEY}"),
            &AllowClipboard,
        ),
        bind(&format!("ctrl-shift-{DENY_CLIPBOARD_KEY}"), &DenyClipboard),
        // No key by default: every free key is one a program may want.
        Shortcut::unbound(SelectAll.name(), Some(KEY_CONTEXT)),
        Shortcut::unbound(ClearScrollback.name(), Some(KEY_CONTEXT)),
    ]
}

/// Cell geometry from the last paint, used to map pointer positions to grid cells.
#[derive(Clone, Copy, Debug)]
pub struct GridGeometry {
    pub origin: Point<Pixels>,
    pub cell_width: Pixels,
    pub line_height: Pixels,
    pub columns: usize,
    pub lines: usize,
    /// Top-left of the cursor cell, for placing IME candidate windows.
    pub cursor_origin: Point<Pixels>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ProcessState {
    Running,
    /// The child exited, with its exit code when one is available.
    Exited(Option<i32>),
    /// A remote tab lost its connection: the program may still run on its host.
    Disconnected(Disconnect),
}

/// A command started at a shell's prompt (its `C` mark) that has not finished (`D` mark).
struct RunningCommand {
    /// The command line as the hover card shows it, when the shell reported it.
    label: Option<String>,
    /// The whole command line, when the shell reported it.
    command: Option<String>,
    started: Instant,
    /// Tells the sidebar once the command has run for [`RUNNING_AFTER`]; dropped with the
    /// command, so one that finishes sooner never shows.
    _reveal: Task<()>,
}

impl RunningCommand {
    fn badge(&self) -> RunningBadge {
        running_badge(self.started.elapsed())
    }
}

/// The key the shell integration scripts bind to their hidden cd (Ctrl+Alt+Shift+F12, which
/// PowerShell reads as a key chord).
const HIDDEN_CD_KEYS: &[u8] = b"\x1b[24;8~";

/// Emitted when what the sidebar and title bar show changes: status, activity, folder or
/// branch.
pub struct TabChanged;

/// Emitted when the program set another title. Apart from [`TabChanged`]: an agent animates its
/// title while it works, and a tab with its own name doesn't show it.
pub struct TitleChanged;

/// Emitted when a Claude Code or Copilot CLI session's program exited: the tab goes on as a
/// shell.
pub struct AgentExited;

/// A background agent changed to a status the user should see.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentNotice {
    /// What the agent waits for, `None` when it did not say (a bell).
    NeedsAttention(Option<WaitReason>),
    Finished,
    Exited(Option<i32>),
}

impl AgentNotice {
    fn for_change(
        before: AgentStatus,
        after: AgentStatus,
        wait_reason: Option<WaitReason>,
    ) -> Option<Self> {
        if before == after {
            return None;
        }
        match after {
            AgentStatus::NeedsAttention => Some(Self::NeedsAttention(wait_reason)),
            AgentStatus::Idle if before == AgentStatus::Working => Some(Self::Finished),
            _ => None,
        }
    }
}

/// Emitted when a file path is Ctrl+clicked: the file is to be shown in the viewer.
pub struct OpenFileRequest {
    pub path: PathBuf,
    pub place: FilePlace,
}

pub struct LastCommandChanged;

/// The user changed the agent status from this tab (an interrupt key): the window must not
/// ask for attention over it.
pub struct StatusSeen;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum StatusReporting {
    Hooks,
    OutputActivity,
}

/// One terminal session and its interaction state.
pub struct TerminalView {
    pub(crate) session: Session,
    /// Shown until the program sets a title.
    name: String,
    /// Folder the session was started in, used while the child's own cannot be read.
    launch_folder: Option<PathBuf>,
    location: Option<Location>,
    /// Reads [`Self::location`] off the UI thread; dropping it cancels it.
    location_read: Option<Task<()>>,
    /// The "Git status in tabs and explorer" switch: off reads no branch for [`Self::location`].
    git_status: bool,
    /// How the program parses typed paths.
    pub(crate) shell: ShellSyntax,
    /// Agent status from hooks or progress reports once the provider sends its first one;
    /// `None` for sessions without either. In a shell tab, only while an agent runs in place.
    agent: Option<AgentTracker>,
    /// The agent's running subagents, from its hooks.
    subagents: Subagents,
    /// The agent's conversation, saved with the tab to resume it at the next start.
    conversation: Conversation,
    mode: AgentModeState,
    /// The agent finished a turn while the tab was hidden, or the user marked it Ready for
    /// review (tab menu); cleared when it is shown. Kept after an in-place agent's run ends
    /// (the shell tab shows Ready for review).
    finished_unseen: bool,
    /// An agent running in place in this shell tab (its `N` mark until its `X` end mark, else
    /// the command's `D`).
    in_place: InPlaceAgent,
    /// The agents whose hooks this shell tab's environment carries (`shell_env`): with full
    /// activity hooks, their in-place status comes from hooks from the start.
    in_place_hooks: Vec<AgentId>,
    /// The program rang the bell (BEL) while the tab was hidden; cleared when it is shown.
    bell_unseen: bool,
    /// Clipboard writes (OSC 52) waiting for Allow or Deny, and "Always for this tab".
    clipboard: ClipboardGuard,
    /// Hidden views do not paint, so they acknowledge wakeups themselves.
    visible: bool,
    /// Runs while the session counts as active, to report when it goes quiet.
    activity_task: Option<Task<()>>,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) geometry: Option<GridGeometry>,
    /// IME composition text not yet committed.
    pub(crate) marked_text: Option<String>,
    pub(crate) history_popup: Option<HistoryPopup>,
    /// The shell's launcher id, which its commands are kept under in the history
    /// (`launcher::shell_key`); set once when the session starts.
    pub(crate) shell_key: String,
    pub(crate) last_command: workspace_model::LastCommand,
    last_command_supported: bool,
    /// How many "Clear saved session commands" requests this tab has handled.
    saved_cleared_seen: u32,
    /// The history switches last acted on; settings changes that leave them alone are ignored.
    workspace_features: WorkspaceFeatures,
    pub(crate) search: TerminalSearch,
    search_bar: Option<search::SearchBar>,
    /// Draws again once the search may rebuild for output it held back.
    search_retry: Option<Task<()>>,
    title: Option<String>,
    /// A remote tab's host, as its launch named it.
    host: Option<String>,
    process: ProcessState,
    /// The program was not started yet ([`Self::prepare`]).
    starting: Option<Starting>,
    /// An exited tab's restart is under way (off this thread): set by
    /// [`Self::begin_restart`], cleared by [`Self::end_restart`] when it fails; on success the
    /// view is replaced.
    restarting: bool,
    /// The multi-line paste question is open (`paste.rs`): set when it opens, cleared when it
    /// closes by any way out.
    paste_question_open: bool,
    /// Set by the shell integration marks; agent sessions keep their hook status instead.
    running_command: Option<RunningCommand>,
    /// Where [`Self::change_dir`] leaves the folder for the shell's hidden cd key binding;
    /// `None` when the shell has none.
    cd_file: Option<PathBuf>,
    /// Writing `cd_file` before sending the hidden cd keys.
    cd_task: Option<Task<()>>,
    /// The restored tab's command, waiting for the shell's first prompt to run again
    /// (`rerun.rs`); dropped when the user types first.
    pending_restart: Option<PendingRestart>,
    /// Held while `cd_file` is written or removed; true once it was removed (the view is
    /// gone), so a write that had not started yet doesn't leave the file behind.
    cd_removed: Arc<Mutex<bool>>,
    pointer: PointerState,
    /// The right-click menu (`context_menu.rs`).
    context_menu: TerminalMenu,
    pub(crate) scrollbar: ScrollbarState,
    pub(crate) link_hover: LinkHover,
    /// For links to `~/` paths.
    home: Option<PathBuf>,
    _session_events: Task<()>,
    /// How many times the view was rendered, for the tests of its caching.
    #[cfg(test)]
    renders: usize,
}

/// A remote session being started, or why it could not be (see
/// [`TerminalView::start_remote`]).
pub type RemoteStarted = oneshot::Receiver<io::Result<Session>>;

/// Where a session's events go until its view takes them (they queue meanwhile), and what the
/// session starts with: the launch with the terminal colors' environment, size and palette.
pub struct SessionEvents {
    callback: EventCallback,
    receiver: mpsc::UnboundedReceiver<SessionEvent>,
    spec: LaunchSpec,
    size: TermDimensions,
    palette: Palette,
}

impl SessionEvents {
    pub(crate) fn new(spec: &LaunchSpec, cx: &App) -> Self {
        let (sender, receiver) = mpsc::unbounded();
        let callback: EventCallback = Arc::new(move |event| {
            let _ = sender.unbounded_send(event);
        });
        let palette = settings_file::terminal_palette(cx);
        // Tells programs that read it at start whether the background is dark or light; it
        // goes stale if the terminal colors change later (OSC 11 answers follow).
        let mut spec = spec.clone();
        spec.env
            .insert("COLORFGBG".into(), palette.colorfgbg().into());
        Self {
            callback,
            receiver,
            spec,
            size: terminal_size::current(cx),
            palette,
        }
    }

    /// How a remote session `id` shows here with these events.
    pub(crate) fn local_view(&self, id: u64) -> LocalView {
        LocalView {
            id,
            palette: self.palette,
            callback: self.callback.clone(),
        }
    }
}

impl TerminalView {
    /// Session `id` for `spec` on this machine, tracking hook status when hooks were installed.
    /// Its program runs once the returned start did, off this thread, and
    /// [`Self::program_started`] was told; `plugins` are written just before.
    pub fn prepare(
        id: u64,
        spec: &LaunchSpec,
        reporting: StatusReporting,
        plugins: Option<PluginFiles>,
        shell_key: String,
        cx: &mut App,
    ) -> (Entity<Self>, ProgramStart) {
        debug_assert!(
            spec.host.is_none(),
            "a remote launch starts with start_remote"
        );
        let events = SessionEvents::new(spec, cx);
        let (session, start) = Session::prepare(
            id,
            spec.kind,
            events.size,
            events.palette,
            events.callback.clone(),
        );
        let start: StartProgram = Box::new(move |spec| start.run(spec));
        #[cfg(test)]
        let (session, start) = if cx.has_global::<test_sessions::DetachedSessions>() {
            cx.set_global(test_sessions::LastDetachedLaunch(spec.clone()));
            let callback = events.callback.clone();
            let detached = test_sessions::detached_session(id, spec.kind, callback);
            (detached, Box::new(|_: &LaunchSpec| Ok(())) as StartProgram)
        } else {
            (session, start)
        };
        let start = ProgramStart::new(events.spec, plugins, start);
        let view = cx.new(|cx| {
            let mut view = Self::new(session, spec, reporting, shell_key, Task::ready(()), cx);
            view.starting = Some(Starting::new(events.receiver, cx));
            view
        });
        (view, start)
    }

    /// Start `spec` as session `id` on its host (docs/remote.md), off this thread: the
    /// session arrives on the receiver, to be shown with [`TerminalView::with_session`] and
    /// the returned events.
    pub fn start_remote(
        id: u64,
        spec: &LaunchSpec,
        cx: &mut App,
    ) -> io::Result<(SessionEvents, RemoteStarted)> {
        let events = SessionEvents::new(spec, cx);
        let started = remote_hosts::start(
            id,
            &events.spec,
            events.size,
            events.palette,
            events.callback.clone(),
            cx,
        )?;
        Ok((events, started))
    }

    /// The view of `session`, started from `spec` with `events`' callback.
    pub fn with_session(
        session: Session,
        events: SessionEvents,
        spec: &LaunchSpec,
        reporting: StatusReporting,
        shell_key: String,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| {
            let session_events = Self::listen(events.receiver, cx);
            Self::new(session, spec, reporting, shell_key, session_events, cx)
        })
    }

    fn listen(
        mut events: mpsc::UnboundedReceiver<SessionEvent>,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        cx.spawn(async move |this, cx| {
            while let Some(event) = events.next().await {
                if this
                    .update(cx, |view, cx| view.on_session_event(event, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
    }

    fn new(
        session: Session,
        spec: &LaunchSpec,
        reporting: StatusReporting,
        shell_key: String,
        session_events: Task<()>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_global::<history::History>(|view, cx| {
            if view.sync_last_command_with_history(cx) {
                cx.emit(LastCommandChanged);
            }
            view.refresh_history(cx);
            cx.notify();
        })
        .detach();
        // Turning a history or last-command switch off closes the popup and drops suggestions
        // at once. The workspace shows this view cached, so it draws again only when notified:
        // any settings change notifies, as the font, its size, the opacity and the colors are
        // all read from the settings while drawing.
        cx.observe_global::<AppSettings>(|view, cx| {
            let palette = settings_file::terminal_palette(cx);
            if palette != view.session.palette() {
                view.session.set_palette(palette);
            }
            view.apply_git_status(settings_file::git_status(cx), cx);
            let features = settings_file::workspace_features(cx);
            if features != view.workspace_features {
                view.workspace_features = features;
                view.refresh_history(cx);
            }
            cx.notify();
        })
        .detach();
        let saved_cleared_seen = cx
            .try_global::<history::History>()
            .map_or(0, history::History::saved_cleared);
        // A remote tab's folder is on its host: nothing here reads it.
        let launch_folder = spec.cwd.clone().filter(|_| spec.host.is_none());
        let mut view = Self {
            saved_cleared_seen,
            workspace_features: settings_file::workspace_features(cx),
            session,
            name: launcher::default_name(spec),
            // The branch follows from `refresh_location` below.
            location: launch_folder
                .clone()
                .map(|folder| Location { folder, head: None }),
            location_read: None,
            git_status: settings_file::git_status(cx),
            launch_folder,
            shell: launcher::shell_syntax(spec),
            agent: (reporting == StatusReporting::Hooks).then(|| AgentTracker::new(Instant::now())),
            subagents: Subagents::default(),
            conversation: Conversation::default(),
            mode: spec
                .kind
                .agent()
                .filter(|_| spec.kind.has_mode_reporting())
                .map_or_else(AgentModeState::default, |agent| {
                    AgentModeState::from_agent_args(agent, &spec.args)
                }),
            finished_unseen: false,
            in_place: InPlaceAgent::default(),
            in_place_hooks: in_place_hooks(spec),
            bell_unseen: false,
            clipboard: ClipboardGuard::default(),
            visible: true,
            activity_task: None,
            focus_handle: cx.focus_handle(),
            geometry: None,
            marked_text: None,
            history_popup: None,
            shell_key,
            last_command: workspace_model::LastCommand::default(),
            last_command_supported: spec.kind == SessionKind::Shell
                && spec.mark_token.is_some()
                && workspace_model::saves_last_command(launcher::shell_syntax(spec)),
            search: TerminalSearch::default(),
            search_bar: None,
            search_retry: None,
            title: None,
            host: spec.host.clone(),
            process: ProcessState::Running,
            starting: None,
            restarting: false,
            paste_question_open: false,
            running_command: None,
            cd_file: spec
                .env
                .get(shell_integration::CD_FILE_ENV)
                .map(PathBuf::from),
            cd_task: None,
            pending_restart: None,
            cd_removed: Arc::default(),
            pointer: PointerState::default(),
            context_menu: TerminalMenu::default(),
            scrollbar: ScrollbarState::default(),
            link_hover: LinkHover::default(),
            home: std::env::home_dir(),
            _session_events: session_events,
            #[cfg(test)]
            renders: 0,
        };
        view.refresh_location(cx);
        view
    }

    #[cfg(test)]
    pub(crate) fn from_test_session(
        session: Session,
        spec: &LaunchSpec,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new(
            session,
            spec,
            StatusReporting::OutputActivity,
            launcher::shell_key(&[], spec),
            Task::ready(()),
            cx,
        )
    }

    #[cfg(test)]
    pub(crate) fn dispatch_test_event(&mut self, event: SessionEvent, cx: &mut Context<Self>) {
        self.on_session_event(event, cx);
    }

    /// Count the (exited) test child as running again, so marks and hooks apply to it.
    #[cfg(test)]
    pub(crate) fn revive_for_test(&mut self) {
        self.process = ProcessState::Running;
    }

    #[cfg(test)]
    pub(crate) fn renders(&self) -> usize {
        self.renders
    }

    pub fn id(&self) -> u64 {
        self.session.id()
    }

    /// The kind the session was started (and is saved) as.
    pub fn kind(&self) -> SessionKind {
        self.session.kind()
    }

    /// The kind whose status policy, icon and notifications apply now: the agent while one
    /// runs in place in this shell tab, else [`Self::kind`].
    pub fn status_kind(&self) -> SessionKind {
        self.in_place.status_kind(self.kind())
    }

    /// The agent running in place in this shell tab, if any.
    pub fn in_place_agent(&self) -> Option<AgentId> {
        self.in_place.agent()
    }

    /// Whether the shell waits at its prompt: no command runs per the shell integration marks
    /// (always, without them) and the process is alive.
    pub fn at_prompt(&self) -> bool {
        self.running_command.is_none() && self.process == ProcessState::Running
    }

    /// Why closing the tab would stop work (a running command, a working or waiting agent),
    /// or `None` when it can close without asking.
    pub fn busy_reason(&self) -> Option<BusyReason> {
        let agent = self.agent.as_ref().map(|agent| match agent.status() {
            AgentStatus::Working => AgentActivity::Working,
            AgentStatus::NeedsAttention => AgentActivity::Waiting,
            AgentStatus::Idle | AgentStatus::Exited => AgentActivity::Idle,
        });
        TabActivity {
            exited: self.process != ProcessState::Running,
            agent,
            // An agent running in place is the command; its status decides.
            command_running: self.running_command.is_some() && self.in_place.agent().is_none(),
            command: self
                .running_command
                .as_ref()
                .and_then(|running| running.label.clone()),
        }
        .busy_reason()
    }

    /// Make the shell change to `folder`: through its hidden key binding when it has one and
    /// reports its prompt (the typed line is kept and the prompt redrawn), else by typing a
    /// `cd` line.
    pub fn change_dir(&mut self, folder: &Path, cx: &mut Context<Self>) -> Result<(), TypeError> {
        if let Some(file) = self.cd_file.clone()
            && self.session.prompt_input().is_some()
        {
            let text = file_tree::typeable(folder)?.to_owned();
            let folder = folder.to_path_buf();
            let removed = self.cd_removed.clone();
            // Written off the UI thread (the config folder may be slow); the keys go once it is.
            // A newer change replaces this one.
            self.cd_task = Some(cx.spawn(async move |this, cx| {
                let written = cx
                    .background_spawn(async move {
                        let removed = removed.lock().unwrap_or_else(PoisonError::into_inner);
                        !*removed && fs::write(&file, text).is_ok()
                    })
                    .await;
                let _ = this.update(cx, |view, cx| {
                    // A command started meanwhile would get the keys (or the `cd` line).
                    if view.session.prompt_input().is_none() {
                        return;
                    }
                    if written {
                        view.send_input(Cow::Borrowed(HIDDEN_CD_KEYS), cx);
                    } else if let Ok(command) = cd_command(&folder, view.shell) {
                        view.type_text(command, cx);
                    }
                });
            }));
            return Ok(());
        }
        let command = cd_command(folder, self.shell)?;
        self.type_text(command, cx);
        Ok(())
    }

    /// Where the session works now, as of the last tab change.
    pub fn location(&self) -> Option<&Location> {
        self.location.as_ref()
    }

    /// The child's folder now, else the last one known, else the one it started in.
    pub fn current_folder(&self) -> Option<PathBuf> {
        self.session
            .current_dir()
            .or_else(|| {
                self.location
                    .as_ref()
                    .map(|location| location.folder.clone())
            })
            .or_else(|| self.launch_folder.clone())
    }

    /// A remote tab's folder on its host, as its server last reported it; `None` for a local
    /// tab. Not a path on this machine: keep it out of [`Self::current_folder`].
    pub fn remote_folder(&self) -> Option<String> {
        self.session.remote_folder()
    }

    /// The program's title, or the session's default name.
    pub fn name(&self) -> &str {
        self.title.as_deref().unwrap_or(&self.name)
    }

    /// The program's exit code once it exited with one.
    fn exit_code(&self) -> Option<i32> {
        match self.process {
            ProcessState::Exited(code) => code,
            ProcessState::Running | ProcessState::Disconnected(_) => None,
        }
    }

    pub fn tab_status(&self) -> TabStatus {
        // A bell asks for the user like a waiting prompt, for programs without status hooks; so
        // does a clipboard write waiting for an answer.
        let asks = self.bell_unseen || self.clipboard.pending().is_some();
        if asks && self.process == ProcessState::Running {
            return TabStatus::NeedsAttention;
        }
        if let Some(agent) = &self.agent {
            return match agent.status() {
                AgentStatus::Idle if self.finished_unseen => TabStatus::ReadyForReview,
                AgentStatus::Idle => TabStatus::Idle,
                AgentStatus::Working => TabStatus::Working,
                AgentStatus::NeedsAttention => TabStatus::NeedsAttention,
                AgentStatus::Exited => TabStatus::Exited(self.exit_code()),
            };
        }
        match self.process {
            ProcessState::Exited(code) => TabStatus::Exited(code),
            ProcessState::Disconnected(_) => TabStatus::Disconnected,
            // Left by an in-place agent's run until the tab is selected.
            ProcessState::Running if self.finished_unseen => TabStatus::ReadyForReview,
            ProcessState::Running
                if self.in_place.agent().is_none()
                    && self
                        .running_command
                        .as_ref()
                        .is_some_and(|running| running.badge() != RunningBadge::Hidden) =>
            {
                TabStatus::Running
            }
            ProcessState::Running if self.activity_task.is_some() => TabStatus::Active,
            ProcessState::Running if self.status_kind().unavailable_without_hooks() => {
                TabStatus::Unavailable
            }
            ProcessState::Running => TabStatus::Quiet,
        }
    }

    /// The running command's line for the hover card, while the status is
    /// [`TabStatus::Running`] and the shell reported it.
    pub fn running_label(&self) -> Option<&str> {
        if self.tab_status() != TabStatus::Running {
            return None;
        }
        self.running_command.as_ref()?.label.as_deref()
    }

    /// How long the running command has run (from its `C` mark), while the status is
    /// [`TabStatus::Running`].
    pub fn running_for(&self, now: Instant) -> Option<Duration> {
        if self.tab_status() != TabStatus::Running {
            return None;
        }
        let running = self.running_command.as_ref()?;
        Some(now.saturating_duration_since(running.started))
    }

    /// Whether the Running badge pulses: only for the first seconds of a command.
    pub fn running_pulses(&self) -> bool {
        self.tab_status() == TabStatus::Running
            && self
                .running_command
                .as_ref()
                .is_some_and(|running| running.badge() == RunningBadge::Pulsing)
    }

    /// How long the agent has been working on the current turn, or `None` when it is not
    /// working. Tool calls keep the lap running; waiting for a permission decision ends it.
    pub fn working_for(&self, now: Instant) -> Option<Duration> {
        self.agent.as_ref()?.working_for(now)
    }

    /// Whether "Mark as ready for review" applies: an agent (spawned or in place) whose turn
    /// ended. Only an agent with a status shows Idle; Ready for review is another status.
    pub fn can_mark_ready(&self) -> bool {
        self.tab_status() == TabStatus::Idle
    }

    /// Put back the Ready for review that selecting the tab cleared. It lasts until the tab is
    /// selected again (`show`), the agent's status changes (`update_agent`) or its in-place
    /// run starts over or the shell exits.
    pub fn mark_ready_for_review(&mut self, cx: &mut Context<Self>) {
        if !self.can_mark_ready() {
            return;
        }
        self.finished_unseen = true;
        cx.emit(TabChanged);
    }

    /// Stop painting the view; only the selected tab is painted.
    pub fn hide(&mut self) {
        self.visible = false;
        self.history_popup = None;
        self.link_hover = LinkHover::default();
        self.marked_text = None;
        self.close_context_menu();
        self.release_pointer();
        // A wakeup sent before the next paint would never be acknowledged by `prepaint`.
        self.session.ack_wakeup();
    }

    /// Paint the view again, clearing a finished turn or a bell it showed while hidden.
    pub fn show(&mut self, cx: &mut Context<Self>) {
        self.visible = true;
        let was_done = std::mem::take(&mut self.finished_unseen);
        let rang = std::mem::take(&mut self.bell_unseen);
        self.refresh_location(cx);
        if was_done || rang {
            cx.emit(TabChanged);
        }
        self.refresh_history(cx);
        cx.notify();
    }

    /// Re-read the child's folder and its git branch off the UI thread (on a network share or a
    /// WSL path the read can take long enough to freeze the window), telling the sidebar when
    /// either changed. A newer read replaces one still running. When the folder cannot be read
    /// (exited child, unsupported platform) the last known one is kept.
    fn refresh_location(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.current_folder() else {
            return;
        };
        let read_location = match self.git_status {
            true => Location::read,
            false => Location::without_branch,
        };
        let read = cx.background_spawn(async move { read_location(folder) });
        self.location_read = Some(cx.spawn(async move |this, cx| {
            let location = read.await;
            let _ = this.update(cx, |view, cx| view.set_location(location, cx));
        }));
    }

    /// Read the folder and its branch again, now (a branch switch from the Git page; the tab
    /// may print nothing about it).
    pub fn refresh_branch(&mut self, cx: &mut Context<Self>) {
        self.refresh_location(cx);
    }

    /// Follow the "Git status in tabs and explorer" switch: read the location again, with or
    /// without its branch (a read going is replaced, so its branch is never shown).
    fn apply_git_status(&mut self, git_status: bool, cx: &mut Context<Self>) {
        if git_status == self.git_status {
            return;
        }
        self.git_status = git_status;
        self.refresh_location(cx);
    }

    fn set_location(&mut self, location: Location, cx: &mut Context<Self>) {
        self.location_read = None;
        if self.location.as_ref() == Some(&location) {
            return;
        }
        let folder_changed = self.history_folder() != Some(location.folder.as_path());
        self.location = Some(location);
        if folder_changed {
            // The history popup and the inline suggestion rank by this folder.
            self.history_folder_changed(cx);
        }
        cx.emit(TabChanged);
    }

    #[cfg(all(test, unix))]
    pub(crate) fn set_location_for_test(&mut self, location: Location, cx: &mut Context<Self>) {
        self.set_location(location, cx);
    }

    /// Tell the sidebar something changed, refreshing the folder and branch too: a shell's
    /// output bursts end around `cd` and `git checkout`, and hook events follow Claude Code's
    /// commands, so the location is read then instead of polled.
    fn refresh_location_and_notify(&mut self, cx: &mut Context<Self>) {
        self.refresh_location(cx);
        cx.emit(TabChanged);
    }

    pub fn agent_mode(&self) -> Option<AgentMode> {
        self.mode.mode()
    }

    fn supports_last_command(&self) -> bool {
        self.last_command_supported
    }

    pub fn restore_last_command(&mut self, command: Option<String>, cx: &mut Context<Self>) {
        if self.supports_last_command() {
            self.last_command.restore(command);
            cx.notify();
        }
    }

    pub fn last_command(&self) -> Option<&str> {
        self.last_command.saved()
    }

    /// Apply a raw report from this session's hooks, as its agent integration decodes it.
    pub fn apply_report(&mut self, report: &AgentReport, at: u64, cx: &mut Context<Self>) {
        let Some(agent) = self.status_kind().agent() else {
            return;
        };
        self.track_conversation(report, cx);
        let event = report.decode(agent);
        if let Some(subagent_event) = report.subagent_event(agent) {
            self.apply_subagent_event(agent, subagent_event, event, at, cx);
        }
        if let Some(event) = event {
            self.apply_hook_event(event, at, cx);
        }
    }

    /// The agent's running subagents, in start order.
    pub fn subagents(&self) -> &[Subagent] {
        self.subagents.running()
    }

    /// `hook` is the same report as a main-agent event: a permission request autopilot
    /// answers itself leaves the subagent working.
    fn apply_subagent_event(
        &mut self,
        agent: AgentId,
        event: SubagentEvent,
        hook: Option<AgentEvent>,
        at: u64,
        cx: &mut Context<Self>,
    ) {
        if self.process != ProcessState::Running {
            return;
        }
        let auto_approved = matches!(hook, Some(AgentEvent::Hook(hook))
            if hook
                .for_mode(self.mode.mode(), agent.autopilot_approves_permissions())
                .is_none());
        if matches!(event, SubagentEvent::Waiting { .. }) && auto_approved {
            return;
        }
        if self.subagents.apply(event, at) {
            cx.emit(TabChanged);
        }
    }

    /// Mode reports must not change activity, lap time or the unseen-finished badge.
    pub fn apply_hook_event(&mut self, event: AgentEvent, at: u64, cx: &mut Context<Self>) {
        if self.process != ProcessState::Running {
            return;
        }
        let kind = self.status_kind();
        let Some(agent_id) = kind.agent() else {
            return;
        };
        match event {
            AgentEvent::Hook(event) => self.apply_status_hook(agent_id, event, at, cx),
            AgentEvent::ModeChanged(mode)
                if kind.has_mode_reporting() && self.mode.apply(mode, at) =>
            {
                cx.emit(TabChanged);
            }
            AgentEvent::ModeChanged(_) => {}
        }
    }

    fn apply_status_hook(
        &mut self,
        agent_id: workspace_model::AgentId,
        event: agent_status::HookEvent,
        at: u64,
        cx: &mut Context<Self>,
    ) {
        let Some(event) =
            event.for_mode(self.mode.mode(), agent_id.autopilot_approves_permissions())
        else {
            return;
        };
        // Permission hooks can arrive before the first terminal progress report.
        if self.agent.is_none()
            && self.status_kind().has_progress_status()
            && matches!(event, agent_status::HookEvent::InputRequested(_))
        {
            self.agent = Some(AgentTracker::new(Instant::now()));
            self.activity_task = None;
        }
        let policy = agent_id.activity();
        self.update_agent(|agent| agent.apply_hook(event, at, policy), cx);
    }

    /// Apply a progress report. Its first one switches the tab from output activity to agent
    /// status; a provider that never reports progress keeps the former.
    fn apply_progress(&mut self, state: ProgressState, at: u64, cx: &mut Context<Self>) {
        if !self.status_kind().has_progress_status() {
            return;
        }
        let adopted = self.agent.is_none();
        if adopted {
            self.agent = Some(AgentTracker::new(Instant::now()));
            self.activity_task = None;
        }
        let changed = self.update_agent(|agent| agent.apply_progress(state, at), cx);
        if adopted && !changed {
            cx.emit(TabChanged);
        }
    }

    /// Change the agent status and tell the sidebar when it changed. Returns whether it did.
    fn update_agent(
        &mut self,
        change: impl FnOnce(&mut AgentState),
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(agent) = self.agent.as_mut() else {
            return false;
        };
        let Some(change) = agent.update(change, Instant::now()) else {
            return false;
        };
        self.finished_unseen = finished_unseen(change.before, change.after, self.visible);
        if !self.visible
            && let Some(notice) =
                AgentNotice::for_change(change.before, change.after, agent.wait_reason())
        {
            cx.emit(notice);
        }
        self.refresh_location_and_notify(cx);
        true
    }

    fn on_session_event(&mut self, event: SessionEvent, cx: &mut Context<Self>) {
        match event {
            SessionEvent::Wakeup => {
                if !self.on_wakeup(cx) {
                    return;
                }
            }
            SessionEvent::TitleChanged(title) => {
                self.on_title_changed(title, cx);
                return;
            }
            SessionEvent::Bell => {
                if !self.on_bell(cx) {
                    return;
                }
            }
            SessionEvent::CommandStarted(command) => self.on_command_started(command, cx),
            SessionEvent::CommandExecuted(command) => {
                self.history_popup = None;
                self.record_executed(command, cx);
            }
            SessionEvent::CommandFinished(exit) => {
                let had = self.restartable_command().is_some();
                self.running_command = None;
                self.report_running_change(had, cx);
                let tab = self.tab_at_end();
                if let Some(outcome) = self.in_place.end(RunEnd::CommandFinished(exit), tab) {
                    self.finish_in_place(outcome, cx);
                }
                if self.agent.is_none() {
                    // The command may have changed the folder or the branch.
                    self.refresh_location_and_notify(cx);
                }
            }
            SessionEvent::AgentStarted(agent) => self.start_in_place(agent, cx),
            SessionEvent::AgentFinished(exit) => self.on_agent_finished(exit, cx),
            SessionEvent::ProgressChanged { state, at } => self.apply_progress(state, at, cx),
            SessionEvent::ClipboardStore(clipboard, text) => {
                self.on_clipboard_store(clipboard, text, cx);
                return;
            }
            SessionEvent::Exited(code) => self.on_exited(code, cx),
            SessionEvent::Disconnected(reason) => self.on_disconnected(reason, cx),
            SessionEvent::RemoteFolderChanged => cx.emit(TabChanged),
        }
        self.refresh_history(cx);
        cx.notify();
    }

    /// A shell sets its title at each prompt, so around `cd` and `git checkout` (also to the
    /// same title); an agent's folder is read on its status changes instead.
    fn on_title_changed(&mut self, title: Option<String>, cx: &mut Context<Self>) {
        if self.status_kind().is_shell() {
            self.refresh_location(cx);
        }
        if title == self.title {
            return;
        }
        self.title = title;
        cx.emit(TitleChanged);
    }

    fn on_wakeup(&mut self, cx: &mut Context<Self>) -> bool {
        self.search.invalidate();
        self.track_activity(cx);
        self.refresh_link_hover(cx);
        self.put_pick_if_shown(cx);
        if !self.visible {
            // Nothing paints, so re-arm here to keep hearing about output.
            self.session.ack_wakeup();
            return false;
        }
        true
    }

    fn on_bell(&mut self, cx: &mut Context<Self>) -> bool {
        let kind = self.status_kind();
        let hooked = self.agent.is_some() && kind.hooks_precede_bell();
        if self.visible || self.bell_unseen || hooked {
            return false;
        }
        self.bell_unseen = true;
        if !kind.is_shell() {
            // A bell replaces the tab's toast: keep the reason a pending request gave.
            let wait_reason = self.agent.as_ref().and_then(AgentTracker::wait_reason);
            cx.emit(AgentNotice::NeedsAttention(wait_reason));
        }
        cx.emit(TabChanged);
        true
    }

    /// Command history off: nothing is collected or captured. "Remember last shell command" off
    /// (or "Restore previous tabs" off) only stops the capture.
    fn record_executed(&mut self, command: ExecutedCommand, cx: &mut Context<Self>) {
        let features = settings_file::workspace_features(cx);
        if !features.history().records() {
            self.last_command.dismiss();
            return;
        }
        if self.supports_last_command()
            && features.captures_last_command()
            && self.last_command.record(&command.command)
        {
            cx.emit(LastCommandChanged);
        }
        history::record(command, &self.shell_key, cx);
    }

    /// Apply a forgotten command and a "clear saved session commands" request to this tab's
    /// saved last command. Returns whether it changed.
    fn sync_last_command_with_history(&mut self, cx: &Context<Self>) -> bool {
        let history = cx.global::<history::History>();
        let forgotten = history.forgotten().is_some_and(|(command, scope)| {
            scope.covers(Some(&self.shell_key)) && self.last_command.forget(command)
        });
        let cleared = history.saved_cleared() != self.saved_cleared_seen;
        self.saved_cleared_seen = history.saved_cleared();
        let cleared = cleared && self.last_command.clear();
        forgotten || cleared
    }

    fn on_command_started(&mut self, command: Option<String>, cx: &mut Context<Self>) {
        let had = self.restartable_command().is_some();
        self.pending_restart = None;
        let label = command
            .as_deref()
            .and_then(|command| command_label(command, COMMAND_LABEL_CHARS));
        if let Some(running) = self.running_command.as_mut() {
            running.label = label;
            running.command = command;
            self.report_running_change(had, cx);
            if self.agent.is_none() {
                cx.emit(TabChanged);
            }
            return;
        }
        self.running_command = Some(RunningCommand {
            label,
            command,
            started: Instant::now(),
            _reveal: self.reveal_running(cx),
        });
        self.report_running_change(had, cx);
        cx.emit(TabChanged);
    }

    /// An agent's `N` mark while a command runs in this shell tab: the tab shows that agent's
    /// status, as an agent tab of its kind would, until the command's `D` mark.
    fn start_in_place(&mut self, agent: AgentId, cx: &mut Context<Self>) {
        if self.process != ProcessState::Running || !self.kind().is_shell() {
            return;
        }
        self.in_place.start(agent, self.title.clone());
        // Like an agent tab: full hooks report from the start, when they were attached;
        // progress-driven status starts with the first report.
        let hooked =
            agent.activity() == ActivityPolicy::FullHooks && self.in_place_hooks.contains(&agent);
        self.agent = hooked.then(|| AgentTracker::new(Instant::now()));
        if hooked {
            self.activity_task = None;
        }
        self.mode = AgentModeState::default();
        self.subagents.clear();
        self.finished_unseen = false;
        cx.emit(TabChanged);
    }

    /// The in-place agent's end mark: the run ends as at the command's `D`, which then ends
    /// nothing more. The rest of the command line (`claude; make`) is a shell command again,
    /// timed from now, so it shows Running only once it has run for [`RUNNING_AFTER`] itself.
    fn on_agent_finished(&mut self, exit: Option<i32>, cx: &mut Context<Self>) {
        let tab = self.tab_at_end();
        let Some(outcome) = self.in_place.end(RunEnd::CommandFinished(exit), tab) else {
            return;
        };
        self.finish_in_place(outcome, cx);
        if self.running_command.is_some() {
            let reveal = self.reveal_running(cx);
            if let Some(running) = self.running_command.as_mut() {
                running.started = Instant::now();
                running._reveal = reveal;
            }
        }
        self.refresh_location_and_notify(cx);
    }

    /// The tab as an ending in-place run sees it.
    fn tab_at_end(&self) -> TabAtEnd {
        TabAtEnd {
            visible: self.visible,
            finished_unseen: self.finished_unseen,
        }
    }

    /// The in-place agent's run ended: back to a shell tab, keeping only a Ready for review.
    /// The caller tells the sidebar.
    fn finish_in_place(&mut self, outcome: RunEndOutcome, cx: &mut Context<Self>) {
        if let Some(code) = outcome.exit_toast {
            cx.emit(AgentNotice::Exited(code));
        }
        self.title = outcome.title;
        self.agent = None;
        self.subagents.clear();
        self.mode = AgentModeState::default();
        self.finished_unseen = outcome.leftover == Leftover::ReadyForReview;
        self.bell_unseen = false;
    }

    /// The exit toast, for an in-place run the shell's exit ends or for an agent tab.
    fn notify_exit(&mut self, code: Option<i32>, cx: &mut Context<Self>) {
        let tab = self.tab_at_end();
        if let Some(outcome) = self.in_place.end(RunEnd::ShellExited(code), tab) {
            self.finish_in_place(outcome, cx);
            return;
        }
        if !self.kind().is_shell() && shows_exit_toast(code, tab) {
            cx.emit(AgentNotice::Exited(code));
        }
    }

    fn on_exited(&mut self, code: Option<i32>, cx: &mut Context<Self>) {
        self.notify_exit(code, cx);
        self.end_process(code, cx);
        if self.resume_failed(code) {
            cx.emit(ResumeFailed);
            return;
        }
        // A failed agent keeps its last screen, so its error can be read.
        if self.kind().has_shell_fallback() && code == Some(0) {
            cx.emit(AgentExited);
        }
    }

    /// No program runs in the tab from now on.
    fn end_process(&mut self, code: Option<i32>, cx: &mut Context<Self>) {
        self.process = ProcessState::Exited(code);
        let had = self.restartable_command().is_some();
        self.running_command = None;
        self.pending_restart = None;
        self.report_running_change(had, cx);
        // Nobody is left to ask on behalf of.
        self.clipboard.deny();
        if let Some(agent) = self.agent.as_mut() {
            agent.exit(Instant::now());
        }
        self.subagents.clear();
        cx.emit(TabChanged);
    }

    /// Tell the sidebar once the running command has run for [`RUNNING_AFTER`], when its status
    /// becomes Running.
    fn reveal_running(&self, cx: &mut Context<Self>) -> Task<()> {
        let started = Instant::now();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(RUNNING_AFTER).await;
            // Should the timer fire a little early, the badge would stay hidden.
            let left = RUNNING_AFTER.saturating_sub(started.elapsed());
            if !left.is_zero() {
                cx.background_executor().timer(left).await;
            }
            let _ = this.update(cx, |view, cx| {
                if view.agent.is_none() && view.in_place.agent().is_none() {
                    cx.emit(TabChanged);
                }
            });
        })
    }

    /// Mark a session without status hooks active on output, and quiet again once no output
    /// arrived for [`ACTIVITY_WINDOW`].
    fn track_activity(&mut self, cx: &mut Context<Self>) {
        if self.agent.is_some() || self.activity_task.is_some() {
            return;
        }
        self.activity_task = Some(cx.spawn(async move |this, cx| {
            loop {
                let Ok(last_output) = this.read_with(cx, |view, _| view.session.last_output())
                else {
                    return;
                };
                // No output yet (a remote tab resized by another client): quiet at once.
                let Some(last_output) = last_output else {
                    break;
                };
                let quiet_at = last_output + ACTIVITY_WINDOW;
                let now = Instant::now();
                if now >= quiet_at {
                    break;
                }
                cx.background_executor().timer(quiet_at - now).await;
            }
            let _ = this.update(cx, |view, cx| {
                view.activity_task = None;
                view.refresh_location_and_notify(cx);
            });
        }));
        cx.emit(TabChanged);
    }

    /// Type `text` into the program as if the user had.
    pub fn type_text(&mut self, text: String, cx: &mut Context<Self>) {
        self.send_input(Cow::Owned(text.into_bytes()), cx);
    }

    /// Send user input to the program, snapping the view back to the live screen.
    fn send_input(&mut self, bytes: Cow<'static, [u8]>, cx: &mut Context<Self>) {
        self.last_command.dismiss();
        self.cancel_restart(cx);
        self.session.scroll_display(Scroll::Bottom);
        self.session.clear_selection();
        self.session.write(bytes);
        cx.notify();
    }

    fn mode(&self) -> TermMode {
        self.session.mode()
    }

    fn on_copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        self.copy_selection(cx);
    }

    /// Without a selection of ours, the key goes on to `on_key_down` and the program: programs
    /// with mouse reporting on (Copilot CLI) keep their own selection and copy it on Ctrl+Insert.
    /// Ctrl+Shift+C stays a plain `Copy`, since it would reach the program as `^C`.
    fn on_copy_or_send(&mut self, _: &CopyOrSend, _: &mut Window, cx: &mut Context<Self>) {
        if !self.copy_selection(cx) {
            cx.propagate();
        }
    }

    /// Copy the selection to the clipboard; false when there is nothing selected.
    fn copy_selection(&self, cx: &mut Context<Self>) -> bool {
        let Some(text) = self
            .session
            .selection_text()
            .filter(|text| !text.is_empty())
        else {
            return false;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        true
    }

    fn on_select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.select_all(cx);
    }

    /// Select the scrollback and the screen; on Linux the selection is also the primary one,
    /// as after a mouse selection.
    fn select_all(&mut self, cx: &mut Context<Self>) {
        write_primary(self.session.select_all(), cx);
        cx.notify();
    }

    fn on_clear_scrollback(&mut self, _: &ClearScrollback, _: &mut Window, cx: &mut Context<Self>) {
        self.clear_scrollback(cx);
    }

    /// Drop the scrollback: the view goes to the bottom, search matches in it go now (not
    /// after the output throttle), and the link under a held Ctrl is looked at again.
    fn clear_scrollback(&mut self, cx: &mut Context<Self>) {
        self.session.clear_scrollback();
        self.search.refresh_now(&mut self.session.lock_term());
        self.refresh_link_hover(cx);
        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        // The open menu has the keyboard, and its keys bubble up here: not for the program.
        if self.context_menu.is_open() {
            return;
        }
        let consumed = self.restart_on_enter(event, cx)
            || self.handle_history_key(&event.keystroke, cx)
            || self.handle_scrollback_shortcut(&event.keystroke, cx)
            || self.forward_key(event, cx);
        if consumed {
            cx.stop_propagation();
        }
    }

    /// Shift+PageUp and Shift+PageDown move through the scrollback history.
    fn handle_scrollback_shortcut(
        &mut self,
        keystroke: &Keystroke,
        cx: &mut Context<Self>,
    ) -> bool {
        if !is_shift_only(&keystroke.modifiers) {
            return false;
        }
        let scroll = match keystroke.key.as_str() {
            "pageup" => Scroll::PageUp,
            "pagedown" => Scroll::PageDown,
            _ => return false,
        };
        self.scroll_scrollback(scroll, cx);
        true
    }

    /// Move through the scrollback on the user's request, showing the scroll bar.
    fn scroll_scrollback(&mut self, scroll: Scroll, cx: &mut Context<Self>) {
        self.session.scroll_display(scroll);
        self.reveal_scrollbar(cx);
        cx.notify();
    }

    /// Show the scroll bar until it has been left alone for [`scrollbar::LINGER`].
    fn reveal_scrollbar(&mut self, cx: &mut Context<Self>) {
        self.scrollbar.revealed = true;
        self.scrollbar.hide_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(scrollbar::LINGER).await;
            let _ = this.update(cx, |view, cx| {
                view.scrollbar.revealed = false;
                cx.notify();
            });
        }));
    }

    /// Drop hover and drag state once there is no history to scroll (e.g. on the alternate
    /// screen), since the bar and its listeners are gone.
    pub(crate) fn set_scrollable(&mut self, scrollable: bool, cx: &mut Context<Self>) {
        if !scrollable && self.scrollbar.is_active() {
            self.scrollbar.hovered = false;
            self.scrollbar.drag_grab = None;
            cx.notify();
        }
    }

    /// A left press on the track starts a thumb drag; off the thumb it first centers the thumb
    /// on the pointer. Returns whether the press was consumed.
    pub(crate) fn scrollbar_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        layout: ScrollbarLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.button != MouseButton::Left || !layout.track.contains(&event.position) {
            return false;
        }
        let Some((top, height)) = layout.thumb() else {
            return false;
        };
        window.focus(&self.focus_handle, cx);
        let y = f32::from(event.position.y - layout.track.origin.y);
        let grab = if (top..top + height).contains(&y) {
            y - top
        } else {
            height / 2.0
        };
        self.scrollbar.drag_grab = Some(grab);
        self.session
            .scroll_to(layout.offset_for_pointer(event.position.y, grab));
        cx.notify();
        true
    }

    /// Drags the thumb, or tracks hover over the track. Returns whether the move was consumed.
    pub(crate) fn scrollbar_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        layout: ScrollbarLayout,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(grab) = self.scrollbar.drag_grab {
            self.session
                .scroll_to(layout.offset_for_pointer(event.position.y, grab));
            cx.notify();
            return true;
        }
        let hovered = layout.track.contains(&event.position);
        if hovered != self.scrollbar.hovered {
            self.scrollbar.hovered = hovered;
            if !hovered {
                self.reveal_scrollbar(cx);
            }
            cx.notify();
        }
        false
    }

    /// Ends a thumb drag. Returns whether the release was consumed.
    pub(crate) fn scrollbar_mouse_up(&mut self, cx: &mut Context<Self>) -> bool {
        if self.scrollbar.drag_grab.take().is_none() {
            return false;
        }
        self.reveal_scrollbar(cx);
        cx.notify();
        true
    }

    fn forward_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let keystroke = &event.keystroke;
        let Some(bytes) = keys::key_to_bytes(keystroke, event.prefer_character_input, self.mode())
        else {
            return false;
        };
        self.send_input(bytes, cx);
        if keys::is_interrupt_key(keystroke) {
            self.on_interrupt_key(cx);
        }
        true
    }

    /// Claude Code runs no hook when Esc or Ctrl+C interrupts its turn, so the forwarded key
    /// ends a working or waiting turn here. The user is looking at the tab: no notice, no
    /// Ready for review, and the workspace records the change as seen (`StatusSeen`).
    fn on_interrupt_key(&mut self, cx: &mut Context<Self>) {
        if !self.visible || self.process != ProcessState::Running {
            return;
        }
        let Some(agent_id) = self.status_kind().agent() else {
            return;
        };
        let at = agent_status::now_micros();
        if self.update_agent(|agent| agent.interrupt(at, agent_id.activity()), cx) {
            cx.emit(StatusSeen);
        }
    }

    fn on_paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        self.paste_clipboard(window, cx);
    }

    /// Without text on the clipboard, the agent running here gets its paste-image key (Claude
    /// Code then reads a copied image from the clipboard itself), any other program `^V`.
    fn on_paste_or_send(&mut self, _: &PasteOrSend, window: &mut Window, cx: &mut Context<Self>) {
        if self.paste_clipboard(window, cx) {
            return;
        }
        match self.image_paste_key() {
            Some(key) => self.send_input(Cow::Borrowed(key), cx),
            None => cx.propagate(),
        }
    }

    /// The running agent's paste-image key; `None` in a remote tab, where the agent reads the
    /// host's clipboard, not the one holding the image.
    fn image_paste_key(&self) -> Option<&'static [u8]> {
        if self.host.is_some() {
            return None;
        }
        self.status_kind().agent()?.image_paste_key(cfg!(windows))
    }

    fn paste_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let text = cx.read_from_clipboard().and_then(|item| item.text());
        self.paste(text, window, cx)
    }
}

/// Make `text` the primary selection, as a mouse selection does (Linux only).
fn write_primary(text: Option<String>, cx: &mut App) {
    #[cfg(target_os = "linux")]
    if let Some(text) = text.filter(|text| !text.is_empty()) {
        cx.write_to_primary(ClipboardItem::new_string(text));
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (text, cx);
}

fn is_shift_only(modifiers: &Modifiers) -> bool {
    modifiers.shift && !modifiers.control && !modifiers.alt
}

impl EventEmitter<TabChanged> for TerminalView {}
impl EventEmitter<TitleChanged> for TerminalView {}
impl EventEmitter<AgentExited> for TerminalView {}
impl EventEmitter<AgentNotice> for TerminalView {}
impl EventEmitter<OpenFileRequest> for TerminalView {}
impl EventEmitter<LastCommandChanged> for TerminalView {}
impl EventEmitter<RemoteAction> for TerminalView {}
impl EventEmitter<ResumeConversation> for TerminalView {}
impl EventEmitter<RunningCommandChanged> for TerminalView {}
impl EventEmitter<ResumeFailed> for TerminalView {}
impl EventEmitter<RestartTab> for TerminalView {}
impl EventEmitter<StatusSeen> for TerminalView {}

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Drop for TerminalView {
    fn drop(&mut self) {
        // Before the session (the first field) hangs up the child: its exit event, sent from
        // the pty thread, must find the receiver gone instead of waking this task from there
        // (gpui's test scheduler fails a test on a wake from another thread).
        drop(mem::replace(&mut self._session_events, Task::ready(())));
        // Left behind when the shell never read it. Off the UI thread: the config folder may
        // be slow.
        // After a write already running, which holds the lock.
        if let Some(file) = self.cd_file.take() {
            let removed = self.cd_removed.clone();
            let _ = thread::Builder::new()
                .name("agentws-remove-cd-file".into())
                .spawn(move || {
                    let mut removed = removed.lock().unwrap_or_else(PoisonError::into_inner);
                    *removed = true;
                    fs::remove_file(file)
                });
        }
    }
}

impl Render for TerminalView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.renders += 1;
        }
        let background = self.session.palette().background;
        // Below 100 % opacity the grid alone paints the translucent background: painted here
        // too, it would be twice as opaque.
        let opaque = settings_file::window_opacity(cx).is_opaque();
        let view = div()
            .size_full()
            .min_h_0()
            .when(opaque, |view| view.bg(to_hsla(background)))
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::on_copy))
            .on_action(cx.listener(Self::on_copy_or_send))
            .on_action(cx.listener(Self::on_paste))
            .on_action(cx.listener(Self::on_paste_or_send))
            .on_action(cx.listener(Self::on_allow_clipboard))
            .on_action(cx.listener(Self::on_deny_clipboard))
            .on_action(cx.listener(Self::on_select_all))
            .on_action(cx.listener(Self::on_clear_scrollback))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_modifiers_changed(cx.listener(Self::on_modifiers_changed))
            .on_scroll(cx.listener(Self::on_scroll))
            .on_any_mouse_down(cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::on_mouse_up))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Middle, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Right, cx.listener(Self::on_mouse_up));

        let history_popup = self.render_history_popup(cx);
        let context_menu = self.render_context_menu();
        let exit_banner = self.exit_banner(cx);
        let search_bar = self.render_terminal_search(cx);
        let clipboard_banner = self.clipboard_banner(cx);
        let resume_banner = self.resume_banner(cx);
        let start_notice = self.start_notice();
        // The banner sits below the grid, which shrinks by its height, so no output is hidden.
        div()
            .size_full()
            .key_context(KEY_CONTEXT)
            .on_action(cx.listener(Self::on_find))
            .on_action(cx.listener(Self::on_close_find))
            .flex()
            .flex_col()
            .children(clipboard_banner)
            .children(resume_banner)
            .children(search_bar)
            .child(
                view.relative()
                    .flex()
                    .flex_col()
                    .child(TerminalElement::new(cx.entity(), self.focus_handle.clone()))
                    .children(start_notice)
                    .children(exit_banner)
                    .children(history_popup)
                    .children(context_menu),
            )
    }
}

impl TerminalView {
    /// The exit bar's text: the exit code, or that a restart is under way.
    fn exit_message(&self, code: Option<i32>) -> String {
        if self.restarting {
            return format!("Starting {} again…", self.name);
        }
        match code {
            Some(code) => format!("Process exited with code {code}"),
            None => "Process exited".to_string(),
        }
    }

    /// A bar below the terminal once the program exited, so a finished tab is told apart from
    /// a quiet one without looking at the sidebar.
    fn exit_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let code = match &self.process {
            ProcessState::Running => return None,
            ProcessState::Exited(code) => *code,
            ProcessState::Disconnected(disconnect) => {
                return Some(self.disconnect_banner(disconnect, cx));
            }
        };
        let message = self.exit_message(code);
        let restart = self.restart_button(cx);
        let theme = cx.theme();
        let banner = div()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .px_3()
            .py_1()
            .text_sm()
            .bg(theme.secondary)
            .border_t_1()
            .border_color(theme.border)
            .text_color(theme.secondary_foreground)
            .child(div().flex_1().min_w_0().child(message))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(shortcuts::with_shortcut("Close the tab", &CloseTab, cx)),
            )
            .children(restart);
        Some(banner.into_any_element())
    }
}

/// IME support: committed text is sent to the program; composition text is shown at the cursor.
impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: 0..0,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked_text
            .as_ref()
            .map(|text| 0..text.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked_text = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.marked_text.take().is_some() {
            cx.notify();
        }
        if !text.is_empty() {
            self.send_input(Cow::Owned(text.as_bytes().to_vec()), cx);
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.last_command.dismiss();
        self.marked_text = (!text.is_empty()).then(|| text.to_string());
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let geometry = self.geometry?;
        Some(Bounds::new(
            geometry.cursor_origin,
            size(geometry.cell_width, geometry.line_height),
        ))
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

/// The agents whose hooks a shell tab's environment carries (`shell_env`); none for other tabs.
fn in_place_hooks(spec: &LaunchSpec) -> Vec<AgentId> {
    if !spec.kind.is_shell() {
        return Vec::new();
    }
    agents()
        .filter(|agent| spec.env.contains_key(agent.hook_artifact_plan().shell_env))
        .collect()
}

/// Whether a status change is a turn ending (Working -> Idle) on a tab the user is not looking
/// at, which the sidebar shows as Ready for review until the tab is selected.
fn finished_unseen(before: AgentStatus, after: AgentStatus, visible: bool) -> bool {
    !visible && before == AgentStatus::Working && after == AgentStatus::Idle
}

#[cfg(test)]
mod tests;

/// Sessions with no program behind them, for tests that need a tab but not its program, so
/// they never wait for a child to exit (ConPTY can take over 30 s to report it on a loaded
/// Windows runner).
#[cfg(test)]
pub(crate) mod test_sessions {
    use std::borrow::Cow;

    use term_core::{EventCallback, Palette, RemoteLink, Session, SessionKind, TermDimensions};

    /// While set, [`super::TerminalView::prepare`] makes a [`detached_session`] instead of
    /// the program, for tests opening tabs through the workspace.
    pub(crate) struct DetachedSessions;

    impl gpui_kit::Global for DetachedSessions {}

    /// While set, tabs start their programs on the background executor, as in the app. Without
    /// it a start runs at once, so a test can wait for its program before the UI tasks run.
    pub(crate) struct BackgroundStarts;

    impl gpui_kit::Global for BackgroundStarts {}

    /// The launch the last [`detached_session`] stood in for, hooks and all.
    pub(crate) struct LastDetachedLaunch(pub(crate) term_core::LaunchSpec);

    impl gpui_kit::Global for LastDetachedLaunch {}

    /// What is typed is counted ([`Session::awaiting_echo`]) and dropped; no output or exit
    /// ever arrives.
    pub(crate) fn detached_session(id: u64, kind: SessionKind, callback: EventCallback) -> Session {
        let size = TermDimensions::new(80, 24);
        let link = Box::new(NoProgram);
        Session::remote(id, kind, size, Palette::default(), callback, link).0
    }

    struct NoProgram;

    impl RemoteLink for NoProgram {
        fn write(&self, _: Cow<'static, [u8]>) {}
        fn resize(&self, _: TermDimensions) {}
        fn close(&self) {}
        fn remote_id(&self) -> u64 {
            0
        }
    }
}
