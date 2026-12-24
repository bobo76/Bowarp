mod busy_close;
mod deleted_files;
mod empty_state;
mod git_pane;
mod merge_requests_pane;
mod open_in_folder;
mod palette;
mod reconnect;
mod renamed_files;
mod restart;
mod settings_pane;
mod sidebar_rows;
mod spinner_clock;
mod start_failure;
mod tab_card;
mod tab_list;
mod tab_search;

use std::collections::HashSet;
use std::io;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use agent_status::{HookMessage, WaitReason};
use futures::StreamExt;
use futures::channel::mpsc::UnboundedReceiver;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::notification::{Notification, NotificationDelivery};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, IconName, Selectable, Sizable, TitleBar, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Action, AnyElement, App, AppContext, ClipboardItem, Context, CursorStyle, DragMoveEvent, Empty,
    Entity, FocusHandle, Focusable, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, Render, SharedString, StatefulInteractiveElement, StyleRefinement, Styled,
    Subscription, Task, WeakEntity, Window, actions, div, px,
};
use term_core::{LaunchSpec, SessionKind};
use workspace_model::layout::Direction;
use workspace_model::pane_width::{self, DEFAULT_VIEWER_FRACTION, ExplorerWidth, ViewerFraction};
use workspace_model::{
    Attention, DropTarget, FeatureSwitch, FileLinkAction, GroupId, Layout, PaneChange, PaneEntry,
    RemoteHost, Shortcut, TabColor, TabHistory, TabId, TabMeta, TabsState, TitleSubject, ToastKind,
    exit_toast_kind, next_attention, pane_change, waiting_count, window_title,
};

use self::git_pane::GitPane;
use self::merge_requests_pane::MergeRequestsPane;
pub(crate) use self::merge_requests_pane::close_merge_request_toast;
use self::open_in_folder::OpenInFolder;
use self::palette::OpenPalette;
use self::settings_pane::SettingsPane;
use self::spinner_clock::SpinnerClock;
use self::start_failure::StartFailure;
use self::tab_card::TabCards;
use self::tab_list::TabList;
use self::tab_search::TabSearch;
use crate::about;
use crate::assets::FILES_ICON;
use crate::command_palette;
use crate::divider_drag::{DIVIDER_WIDTH, DividerDrag};
use crate::file_explorer::{CdAvailability, ExplorerEvent, FileExplorer};
use crate::file_viewer::{FilePlace, FileViewer, ViewerEvent};
use crate::history;
use crate::hooks::AgentHooks;
use crate::keymap;
use crate::launcher::{self, Launcher, launch_name};
use crate::open_menu::OpenMenu;
use crate::perf_readout::PerfReadoutHandle;
use crate::settings_file;
use crate::settings_page::{self, SettingsFileButton};
use crate::shell_integration;
use crate::shortcuts::{
    self, ATTENTION_KEY, CLOSE_TAB_KEY, COMMAND_PALETTE_KEYS, DUPLICATE_TAB_KEY, EXPLORER_KEY,
    GIT_PAGE_KEYS, MERGE_REQUESTS_PAGE_KEYS, NEW_TAB_KEY, SEARCH_KEY, SIDEBAR_KEY,
};
use crate::sidebar::{self, SIDEBAR_WIDTH, TabStatus};
use crate::tab_menu::{GroupCommand, GroupMenuState, TabCommand, TabMenuState};
use crate::tabs_file;
use crate::terminal_view::{
    AgentExited, AgentNotice, LastCommandChanged, OpenFileRequest, RemoteAction, RestartTab,
    ResumeConversation, ResumeFailed, RunningCommandChanged, StatusReporting, StatusSeen,
    TabChanged, TerminalView, TitleChanged,
};
use crate::window_bounds;

const NEW_GROUP_NAME: &str = "New group";
/// Longer than a dialog takes to close and give the keyboard back.
const DIALOG_CLOSE_TIME: Duration = Duration::from_secs(1);
const KEY_CONTEXT: &str = "Workspace";

actions!(
    workspace,
    [
        ToggleFullScreen,
        NextTab,
        PreviousTab,
        NewTab,
        DuplicateTab,
        CloseTab,
        ToggleSidebar,
        ToggleExplorer,
        ToggleGitPage,
        ToggleMergeRequestsPage,
        ToggleCommandPalette,
        SearchTabs,
        NextAttention,
        GoBack,
        GoForward,
        LastTab,
        RenameTab,
        SelectTab1,
        SelectTab2,
        SelectTab3,
        SelectTab4,
        SelectTab5,
        SelectTab6,
        SelectTab7,
        SelectTab8,
        SelectTab9,
        TogglePerformanceReadout,
    ]
);

/// Registers the workspace shortcuts (see `default_bindings`).
pub fn init(cx: &mut App) {
    keymap::add_defaults(cx, default_bindings());
    tab_list::init(cx);
    crate::git_page::init(cx);
    command_palette::init(cx);
    // A global listener, so F11 also works while a dialog or notification has the keyboard
    // (they are not inside the workspace view) or nothing does.
    cx.on_action(|_: &ToggleFullScreen, cx| {
        // X11 without a window manager may never report the focused window; the app has one.
        let Some(window) = cx
            .active_window()
            .or_else(|| cx.windows().into_iter().next())
        else {
            return;
        };
        // The window is being updated while it dispatches the action, so it can't be updated
        // again until the dispatch is over.
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, _| window.toggle_fullscreen());
        });
    });
    // Global too: it changes a setting, whichever pane has the keyboard.
    cx.on_action(|_: &TogglePerformanceReadout, cx| {
        settings_file::toggle_performance_readout(cx);
    });
}

/// Workspace shortcuts, changed by the settings file's `"keybindings"` (see `keymap`). F11
/// toggles full screen. It is bound for the whole window, so it works whichever pane has the
/// keyboard: bindings match before the terminal's key handler, so F11 is not sent to the
/// program. F2 renames the selected tab only while the tab list has the keyboard, so the
/// terminal program still gets it.
fn default_bindings() -> Vec<Shortcut> {
    let bind =
        |keys: &str, action: &dyn Action| Shortcut::new(keys, action.name(), Some(KEY_CONTEXT));
    let mut bindings = vec![
        Shortcut::new("f11", ToggleFullScreen.name(), None),
        bind("ctrl-tab", &NextTab),
        bind("ctrl-shift-tab", &PreviousTab),
        // Not Alt+Left/Right: shells move the cursor by word with them.
        bind("ctrl-alt-left", &GoBack),
        bind("ctrl-alt-right", &GoForward),
        bind("ctrl-`", &LastTab),
        bind(&format!("ctrl-{EXPLORER_KEY}"), &ToggleExplorer),
        bind(GIT_PAGE_KEYS, &ToggleGitPage),
        bind(MERGE_REQUESTS_PAGE_KEYS, &ToggleMergeRequestsPage),
        bind(COMMAND_PALETTE_KEYS, &ToggleCommandPalette),
        bind("ctrl-1", &SelectTab1),
        bind("ctrl-2", &SelectTab2),
        bind("ctrl-3", &SelectTab3),
        bind("ctrl-4", &SelectTab4),
        bind("ctrl-5", &SelectTab5),
        bind("ctrl-6", &SelectTab6),
        bind("ctrl-7", &SelectTab7),
        bind("ctrl-8", &SelectTab8),
        bind("ctrl-9", &SelectTab9),
    ];
    for (key, action) in [
        (NEW_TAB_KEY, &NewTab as &dyn Action),
        (DUPLICATE_TAB_KEY, &DuplicateTab),
        (CLOSE_TAB_KEY, &CloseTab),
        (SIDEBAR_KEY, &ToggleSidebar),
        (SEARCH_KEY, &SearchTabs),
        (ATTENTION_KEY, &NextAttention),
    ] {
        bindings.push(bind(&format!("ctrl-shift-{key}"), action));
    }
    bindings.push(Shortcut::new(
        "f2",
        RenameTab.name(),
        Some(tab_list::KEY_CONTEXT),
    ));
    // No key by default: a diagnostic, and every free key is one a program may want.
    bindings.push(Shortcut::unbound(TogglePerformanceReadout.name(), None));
    bindings
}

/// The action that selects the tab at `index` (Ctrl+1 to Ctrl+9 by default), if any.
pub fn select_tab_action(index: usize) -> Option<&'static str> {
    let actions: [&dyn Action; 9] = [
        &SelectTab1,
        &SelectTab2,
        &SelectTab3,
        &SelectTab4,
        &SelectTab5,
        &SelectTab6,
        &SelectTab7,
        &SelectTab8,
        &SelectTab9,
    ];
    actions.get(index).map(|action| action.name())
}

/// Shown in a window that doesn't own the saved tabs.
const GUEST_WINDOW_NOTICE: &str = "Tabs in this window aren't saved or restored: another \
    Agent Workspace window, opened first, keeps the saved tabs.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabOwnership {
    Owner,
    Guest,
}

/// What the workspace follows of a tab's session view (`listen_to_tab`).
type TabSubscriptions = [Subscription; 12];

struct Tab {
    /// The first session's id, which stays with the tab when tabs move (and when an agent's
    /// tab goes on as a shell, a new session).
    id: u64,
    view: Entity<TerminalView>,
    /// The launch before status hooks were attached, for opening another tab like it.
    spec: LaunchSpec,
    meta: TabMeta,
    /// The file the tab shows beside its terminal; `None` when the viewer is closed.
    viewer: Option<TabViewer>,
    _view_events: TabSubscriptions,
}

struct TabViewer {
    view: Entity<FileViewer>,
    _events: Subscription,
}

/// Keys the "Connecting to <host>" notification of a remote tab being started.
struct RemoteConnecting;

/// Dragged when the file viewer's divider is: the drag moves the divider, nothing follows the
/// pointer.
struct ViewerDivider;

impl Render for ViewerDivider {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// Dragged when the file explorer's right edge is.
struct ExplorerDivider;

impl Render for ExplorerDivider {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// Where `open_tab_in` puts a new tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NewTabPlace {
    /// Ungrouped at the end of the list.
    End,
    /// Right below this tab (see `Layout::add_after`).
    After(TabId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RenameTarget {
    Tab(u64),
    Group(GroupId),
}

/// Where the keyboard goes when a name editor closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RenameOrigin {
    /// A menu or a new group: back to the selected terminal.
    Menu,
    /// F2 in the tab list: back to the list.
    TabList,
    /// The command palette: back to what had the keyboard before it opened
    /// ([`Rename::return_focus`]).
    Palette,
}

/// A tab or group name being edited in the sidebar.
struct Rename {
    target: RenameTarget,
    origin: RenameOrigin,
    /// The name the editor started with.
    shown: String,
    input: Entity<InputState>,
    /// Where a rename the palette started gives the keyboard back (`None`: the selected tab).
    return_focus: Option<FocusHandle>,
    _events: Subscription,
}

/// Window content: the title bar above the tab sidebar and the selected terminal.
pub struct WorkspaceView {
    /// In sidebar order (`layout.tabs()`), so indices match Ctrl+1..9.
    tabs: Vec<Tab>,
    layout: Layout,
    active: usize,
    /// The tabs selected before, for Back, Forward and Last tab.
    tab_history: TabHistory,
    sidebar_visible: bool,
    /// GPU capability is fixed for the lifetime of this window.
    pulse_running: bool,
    /// The platform presents the window's frames (not minimized): sidebar animations run only
    /// then, in case a platform still draws a hidden window.
    window_visible: bool,
    spinner_clock: SpinnerClock,
    /// The title bar's performance readout while its switch is on (`apply_perf_readout_setting`).
    perf_readout: Option<PerfReadoutHandle>,
    _perf_readout_observer: Subscription,
    /// Tabs whose subagent list the user folded in; others show it (not saved).
    folded_subagents: HashSet<u64>,
    explorer: Entity<FileExplorer>,
    /// The "close busy tabs?" question is open (it is never asked twice at once).
    close_question_open: bool,
    /// A tab closed after its question, whose dialog may still give the keyboard back: ends after
    /// `DIALOG_CLOSE_TIME`.
    dialog_closing: Option<Task<()>>,
    _focus_lost: Subscription,
    /// The explorer is on (remembered while a page hides it: `explorer_shown`).
    explorer_visible: bool,
    /// Whether the file explorer and viewer panes work: the "File explorer and viewer" switch
    /// as last applied (it stays on while unsaved edits wait for an answer).
    file_panes_on: bool,
    /// Set while the discard questions for turning the panes off wait for answers, so a second
    /// "off" cannot start a second set. Cleared by Cancel and by the end of the chain.
    file_panes_off_pending: bool,
    /// The file viewer's share of the window width while its divider is dragged; otherwise
    /// the share saved in the settings (`viewer_fraction`), the same in every tab.
    viewer_drag: DividerDrag<f32>,
    /// The same for the explorer's width, in pixels (`explorer_width`).
    explorer_drag: DividerDrag<ExplorerWidth>,
    renaming: Option<Rename>,
    /// The command palette while it is open: set by `toggle_command_palette`, cleared when it
    /// closes (the key again, a choice, Esc, a click outside, the keyboard leaving it).
    palette: Option<OpenPalette>,
    /// The keyboard's place while no tab is open (the empty state), kept for the window's
    /// life; Tab moves on to its buttons.
    empty_focus: FocusHandle,
    /// The empty state gives the keyboard to its default button once drawn (set by
    /// `focus_empty_state`, cleared by that draw or by selecting a tab).
    focus_empty_default: bool,
    /// The folder of the tab whose closing left no tab: where the next new tab starts (memory
    /// only). Cleared when a tab opens.
    last_closed_folder: Option<PathBuf>,
    /// Why start-up left the window without a tab, shown in the empty state (set by
    /// `show_start_failure`, cleared for good when a tab opens).
    start_failure: Option<StartFailure>,
    /// The sidebar menu (tab, group, `+`) that is open, if any.
    menu: OpenMenu,
    search: TabSearch,
    /// The sidebar's tab list as a keyboard stop.
    tab_list: TabList,
    cards: TabCards,
    /// Where the tab being dragged would land, from the last drag move over the sidebar.
    drop_hint: Option<DropTarget>,
    /// For shortening folders to `~` in the sidebar.
    home: Option<PathBuf>,
    tabs_writer: Rc<tabs_file::TabsWriter>,
    next_session_id: u64,
    launchers: Rc<[Launcher]>,
    hooks: Option<Rc<AgentHooks>>,
    settings: SettingsPane,
    git: GitPane,
    merge_requests: MergeRequestsPane,
    _hook_messages: Task<()>,
    _explorer_events: Subscription,
    _file_panes_observer: Subscription,
    /// `History::saved_cleared` / `forgets` as last handled by `scrub_retained_commands`.
    history_seen: (u32, u32),
    _history_observer: Subscription,
    _visibility_observer: Subscription,
    /// The title last given to the window, so it is set only when it changes.
    window_title: String,
    /// Each tab's status at the last `sync_window`, to see which tab turned to want the user.
    window_statuses: Vec<(u64, TabStatus)>,
    _window_sync: Subscription,
    /// How many times the window asked the OS for attention (test windows don't record it).
    #[cfg(test)]
    attention_requests: usize,
}

fn history_counts(cx: &App) -> (u32, u32) {
    cx.try_global::<history::History>()
        .map_or((0, 0), |history| {
            (history.saved_cleared(), history.forgets())
        })
}

impl WorkspaceView {
    pub fn warn_shell_fallback(
        &self,
        failure: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let message = format!("{failure}. Started a fallback shell instead.");
        self.warn_until_dismissed(message, window, cx);
    }

    /// The status hooks could not start: say so until dismissed. A fixed id, so it never
    /// stacks twice.
    pub fn warn_agent_status_off(
        &self,
        message: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        struct AgentStatusOff;
        // Startup runs before the notification layer's root exists.
        cx.defer_in(window, move |_, window, cx| {
            window.push_notification(
                Notification::warning(message)
                    .id::<AgentStatusOff>()
                    .autohide(false),
                cx,
            );
        });
    }

    /// Say in a second window that its tabs are not saved: the first window running owns
    /// `tabs.json` (`instance_lock`). Shown until dismissed; not when tabs aren't saved anyway.
    pub fn note_guest_window(&self, window: &mut Window, cx: &mut Context<Self>) {
        struct GuestWindow;
        if !settings_file::workspace_features(cx).saves_tabs() {
            return;
        }
        // Startup runs before the notification layer's root exists.
        cx.defer_in(window, move |_, window, cx| {
            window.push_notification(
                Notification::info(GUEST_WINDOW_NOTICE)
                    .id::<GuestWindow>()
                    .autohide(false),
                cx,
            );
        });
    }

    pub fn new(
        launchers: Rc<[Launcher]>,
        hooks: Option<Rc<AgentHooks>>,
        mut hook_messages: UnboundedReceiver<HookMessage>,
        tabs_writer: Rc<tabs_file::TabsWriter>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let hook_task = cx.spawn(async move |this, cx| {
            while let Some(message) = hook_messages.next().await {
                if this
                    .update(cx, |workspace, cx| workspace.on_hook_message(message, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        let agents = launchers
            .iter()
            .filter(|launcher| launcher.kind != SessionKind::Shell)
            .cloned()
            .collect();
        let explorer = cx.new(|cx| FileExplorer::new(agents, window, cx));
        let explorer_events = cx.subscribe_in(&explorer, window, Self::on_explorer_event);
        window.set_window_title(about::APP_NAME);
        let window_sync = cx.observe_in(&cx.entity(), window, |workspace, _, window, cx| {
            workspace.sync_window(window, cx);
        });
        let file_panes_observer = cx.observe_global_in::<settings_file::AppSettings>(
            window,
            Self::apply_file_panes_setting,
        );
        let perf_readout_observer =
            cx.observe_global::<settings_file::AppSettings>(Self::apply_perf_readout_setting);
        let history_seen = history_counts(cx);
        let history_observer = cx.observe_global::<history::History>(Self::scrub_retained_commands);
        let visibility_observer =
            cx.observe_window_visibility(window, |workspace, visibility, _, cx| {
                workspace.window_visible = visibility.is_visible();
                cx.notify();
            });
        Self {
            tabs: Vec::new(),
            layout: Layout::default(),
            active: 0,
            tab_history: TabHistory::default(),
            sidebar_visible: true,
            pulse_running: sidebar::pulse_allowed(window),
            window_visible: window.is_visible(),
            spinner_clock: SpinnerClock::default(),
            perf_readout: settings_file::performance_readout(cx)
                .then(|| PerfReadoutHandle::new(cx)),
            _perf_readout_observer: perf_readout_observer,
            folded_subagents: HashSet::new(),
            explorer,
            close_question_open: false,
            dialog_closing: None,
            _focus_lost: cx.on_focus_lost(window, Self::on_focus_lost),
            explorer_visible: false,
            file_panes_on: settings_file::file_panes(cx).panes_enabled(),
            file_panes_off_pending: false,
            viewer_drag: DividerDrag::new(Self::save_viewer_fraction),
            explorer_drag: DividerDrag::new(Self::save_explorer_width),
            renaming: None,
            palette: None,
            empty_focus: cx.focus_handle(),
            focus_empty_default: false,
            last_closed_folder: None,
            start_failure: None,
            menu: OpenMenu::default(),
            search: TabSearch::new(window, cx),
            tab_list: TabList::new(cx),
            cards: TabCards::default(),
            drop_hint: None,
            home: std::env::home_dir(),
            tabs_writer,
            next_session_id: 1,
            launchers,
            hooks,
            settings: SettingsPane::new(cx),
            git: GitPane::new(window, cx),
            merge_requests: MergeRequestsPane::new(window, cx),
            _hook_messages: hook_task,
            _explorer_events: explorer_events,
            _file_panes_observer: file_panes_observer,
            history_seen,
            _history_observer: history_observer,
            _visibility_observer: visibility_observer,
            window_title: about::APP_NAME.to_owned(),
            window_statuses: Vec::new(),
            _window_sync: window_sync,
            #[cfg(test)]
            attention_requests: 0,
        }
    }

    /// "Restore previous tabs" off keeps `tabs.json` as it is, so a cleared or forgotten
    /// command would stay in it and return once restoring is turned on. Remove just the last
    /// commands from that file, through the ordered writer (never on this thread, never from a
    /// guest instance).
    fn scrub_retained_commands(&mut self, cx: &mut Context<Self>) {
        let seen = history_counts(cx);
        let (cleared_seen, forgets_seen) = std::mem::replace(&mut self.history_seen, seen);
        if !self.tabs_writer.is_active() || settings_file::workspace_features(cx).saves_tabs() {
            return;
        }
        if seen.0 != cleared_seen {
            self.tabs_writer.scrub_last_commands(None);
        }
        if seen.1 != forgets_seen
            && let Some((command, _)) = cx.global::<history::History>().forgotten()
        {
            // The saved tabs hold no shell key: the command goes from every one of them.
            self.tabs_writer
                .scrub_last_commands(Some(command.to_owned()));
        }
    }

    /// Start `spec` in a new tab right below the selected one and select it.
    pub fn open_tab(
        &mut self,
        spec: LaunchSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> io::Result<()> {
        self.open_tab_in(spec, self.below_selected(), window, cx)
    }

    /// Right below the selected tab, else at the end of the (empty) list.
    fn below_selected(&self) -> NewTabPlace {
        self.active_tab()
            .map_or(NewTabPlace::End, |tab| NewTabPlace::After(tab.id))
    }

    /// Start `spec` in a new tab at `place` and select it. A remote launch only starts here:
    /// its tab opens once connected (see [`Self::start_remote_tab`]).
    fn open_tab_in(
        &mut self,
        spec: LaunchSpec,
        place: NewTabPlace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> io::Result<()> {
        self.open_tab_once(spec, Vec::new(), place, window, cx)
    }

    /// [`Self::open_tab_in`], the first start also getting `first_start_args` before
    /// `spec`'s arguments (after the hooks' flag): a merge
    /// request's prompt. The tab keeps `spec` alone, so tabs.json, Restart and Duplicate never
    /// see them.
    fn open_tab_once(
        &mut self,
        spec: LaunchSpec,
        first_start_args: Vec<String>,
        place: NewTabPlace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> io::Result<()> {
        let mut launch = spec.clone();
        launch.args.splice(0..0, first_start_args);
        if spec.host.is_some() {
            return self.start_remote_tab(launch, spec, place, window, cx);
        }
        let id = self.next_session_id;
        let (view, view_events) = self.start_session(id, &launch, window, cx)?;
        self.push_tab(id, view, view_events, spec, TabMeta::default());
        self.place_new_tab(id, place, window, cx);
        Ok(())
    }

    /// Put new tab `id` at `place` and select it.
    fn place_new_tab(
        &mut self,
        id: u64,
        place: NewTabPlace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.last_closed_folder = None;
        self.start_failure = None;
        match place {
            NewTabPlace::End => self.layout.add(id),
            NewTabPlace::After(tab) => self.layout.add_after(id, tab),
        }
        self.sync_order(cx);
        if let Some(index) = self.tab_index(id) {
            self.activate(index, window, cx);
        }
    }

    /// Connect to `spec`'s host and start it there on another thread, showing "Connecting"
    /// meanwhile; then open its tab at `place` (after the tab there, or at the end once that
    /// one closed), or show why it could not start until dismissed. Shell integration and
    /// hooks are files and a socket on this machine: a remote tab has neither yet
    /// (docs/remote.md). The tab keeps `saved`: `launch` without its one-shot arguments.
    fn start_remote_tab(
        &mut self,
        launch: LaunchSpec,
        saved: LaunchSpec,
        place: NewTabPlace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> io::Result<()> {
        let id = self.next_session_id;
        let (events, started) = TerminalView::start_remote(id, &launch, cx)?;
        self.next_session_id += 1;
        let host = saved.host.clone().unwrap_or_default();
        window.push_notification(
            Notification::info(format!("Connecting to {host}…"))
                .id1::<RemoteConnecting>(id)
                .autohide(false),
            cx,
        );
        cx.spawn_in(window, async move |workspace, cx| {
            let started = started
                .await
                .unwrap_or_else(|_| Err(io::Error::other("the connection attempt stopped")));
            let _ = workspace.update_in(cx, |workspace, window, cx| {
                window.remove_notification1::<RemoteConnecting>(id, cx);
                match started {
                    Ok(session) => {
                        let shell_key = launcher::shell_key(&workspace.launchers, &saved);
                        let view = TerminalView::with_session(
                            session,
                            events,
                            &launch,
                            StatusReporting::OutputActivity,
                            shell_key,
                            cx,
                        );
                        let view_events = workspace.listen_to_tab(id, &view, window, cx);
                        workspace.push_tab(id, view, view_events, saved, TabMeta::default());
                        workspace.place_new_tab(id, place, window, cx);
                    }
                    Err(err) => {
                        let program = launch_name(&saved);
                        log::error!("failed to start {program} on {host}: {err}");
                        window.push_notification(
                            Notification::error(format!(
                                "Failed to start {program} on {host}: {err}"
                            ))
                            .autohide(false),
                            cx,
                        );
                    }
                }
            });
        })
        .detach();
        Ok(())
    }

    /// Start `spec` in a new tab that is not in the layout yet. Returns its session id.
    fn spawn_tab(
        &mut self,
        spec: LaunchSpec,
        meta: TabMeta,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> io::Result<u64> {
        let id = self.next_session_id;
        let (view, view_events) = self.start_session(id, &spec, window, cx)?;
        self.push_tab(id, view, view_events, spec, meta);
        Ok(id)
    }

    /// Add tab `id`, showing `view`, to the tabs; not to the layout yet.
    fn push_tab(
        &mut self,
        id: u64,
        view: Entity<TerminalView>,
        view_events: TabSubscriptions,
        spec: LaunchSpec,
        meta: TabMeta,
    ) {
        self.tabs.push(Tab {
            id,
            view,
            spec,
            meta,
            viewer: None,
            _view_events: view_events,
        });
    }

    /// Start `spec` as a new session for tab `tab_id`, listening to it.
    fn start_session(
        &mut self,
        tab_id: u64,
        spec: &LaunchSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> io::Result<(Entity<TerminalView>, TabSubscriptions)> {
        // Used up even when the start fails: the failed session's plugin folder is removed on
        // another thread, which must not find the next session's folder there.
        let session_id = self.next_session_id;
        self.next_session_id += 1;
        let mut launch = spec.clone();
        // First: a shell with integration also gets the agents' hooks.
        let typed_agents = settings_file::settings(cx).typed_agent_status.is_on();
        shell_integration::attach(&mut launch, typed_agents);
        let attachment = self.hooks.as_ref().map_or_else(Default::default, |hooks| {
            hooks.attach(session_id, &mut launch)
        });
        let reporting = if attachment.reports_full_activity() {
            StatusReporting::Hooks
        } else {
            StatusReporting::OutputActivity
        };
        let diagnostics = attachment.diagnostics;
        let shell_key = launcher::shell_key(&self.launchers, spec);
        let view = TerminalView::spawn(session_id, &launch, reporting, shell_key, cx).inspect_err(
            |_| {
                if let Some(hooks) = &self.hooks {
                    hooks.remove_session(session_id);
                }
            },
        )?;
        struct AgentHooksUnavailable;
        for diagnostic in diagnostics {
            log::warn!("{diagnostic}");
            cx.defer_in(window, move |_, window, cx| {
                window.push_notification(
                    Notification::warning(diagnostic)
                        .id::<AgentHooksUnavailable>()
                        .autohide(false),
                    cx,
                );
            });
        }
        let view_events = self.listen_to_tab(tab_id, &view, window, cx);
        Ok((view, view_events))
    }

    /// Follow tab `tab_id`'s session view: what it shows, its agent exiting, files it opens,
    /// agent notices, its last command, a remote tab's Reconnect or Start new and Restart, and
    /// status changes the user made there.
    fn listen_to_tab(
        &mut self,
        tab_id: u64,
        view: &Entity<TerminalView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> TabSubscriptions {
        let changed = cx.subscribe(view, |workspace, _, _: &TabChanged, cx| {
            workspace.sync_explorer(cx);
            cx.notify();
        });
        let title = cx.subscribe(view, move |workspace, _, _: &TitleChanged, cx| {
            if workspace.shows_title(tab_id, cx) {
                cx.notify();
            }
        });
        let exited = cx.subscribe_in(
            view,
            window,
            move |workspace, _, _: &AgentExited, window, cx| {
                workspace.fall_back_to_shell(tab_id, window, cx);
            },
        );
        let open_file = cx.subscribe_in(
            view,
            window,
            move |workspace, _, request: &OpenFileRequest, window, cx| {
                workspace.open_file_in(tab_id, request.path.clone(), request.place, window, cx);
            },
        );
        let notice = cx.subscribe_in(
            view,
            window,
            move |workspace, _, notice: &AgentNotice, window, cx| {
                workspace.notify_agent(tab_id, *notice, window, cx);
            },
        );
        let seen = cx.subscribe(view, move |workspace, _, _: &StatusSeen, cx| {
            workspace.record_status_seen(tab_id, cx);
        });
        let last_command = cx.subscribe(view, |workspace, _, _: &LastCommandChanged, cx| {
            workspace.save_tabs(cx);
        });
        let running_command = cx.subscribe(view, |workspace, _, _: &RunningCommandChanged, cx| {
            workspace.save_tabs(cx);
        });
        let remote = cx.subscribe_in(
            view,
            window,
            move |workspace, _, action: &RemoteAction, window, cx| {
                workspace.run_remote_action(tab_id, *action, window, cx);
            },
        );
        let resume = cx.subscribe_in(
            view,
            window,
            move |workspace, _, request: &ResumeConversation, window, cx| {
                workspace.resume_conversation(tab_id, request.0.clone(), window, cx);
            },
        );
        let resume_failed = cx.subscribe_in(
            view,
            window,
            move |workspace, _, _: &ResumeFailed, window, cx| {
                workspace.start_new_conversation(tab_id, window, cx);
            },
        );
        let restart = cx.subscribe_in(
            view,
            window,
            move |workspace, _, _: &RestartTab, window, cx| {
                workspace.restart_tab(tab_id, window, cx);
            },
        );
        [
            changed,
            title,
            exited,
            open_file,
            notice,
            last_command,
            running_command,
            remote,
            resume,
            resume_failed,
            restart,
            seen,
        ]
    }

    /// Restart tab `tab_id`'s agent on conversation `id`. The tab keeps its launch without the
    /// resume flag, so Duplicate and the next resume start from it.
    fn resume_conversation(
        &mut self,
        tab_id: u64,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.tab_index(tab_id) else {
            return;
        };
        let base = self.tabs[index].spec.clone();
        let Some(resume) = base.kind.agent().and_then(|agent| agent.resume_args(&id)) else {
            return;
        };
        let mut spec = base.clone();
        spec.args.extend(resume);
        if let Err(err) = self.replace_tab_session(index, spec, window, cx) {
            window.push_notification(
                Notification::error(format!("Failed to resume the conversation: {err}")),
                cx,
            );
            return;
        }
        let tab = &mut self.tabs[index];
        tab.spec = base;
        tab.view.update(cx, |view, _| view.mark_resumed(id));
    }

    /// The agent no longer had the conversation it was asked to resume: start it again on a
    /// new one, and say so (its own message goes with the screen).
    fn start_new_conversation(&mut self, tab_id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.tab_index(tab_id) else {
            return;
        };
        let spec = self.tabs[index].spec.clone();
        let label = spec.kind.agent().map_or("The agent", |agent| agent.label());
        let message = match self.replace_tab_session(index, spec, window, cx) {
            Ok(()) => format!(
                "Couldn't resume the conversation: {label} no longer has it. Started a new one."
            ),
            Err(err) => format!("Couldn't resume the conversation, nor start a new one: {err}"),
        };
        window.push_notification(Notification::warning(message), cx);
    }

    fn notify_agent(
        &self,
        tab_id: u64,
        notice: AgentNotice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kind = match notice {
            AgentNotice::Exited(code) => exit_toast_kind(code),
            AgentNotice::NeedsAttention(_) | AgentNotice::Finished => ToastKind::AgentStatus,
        };
        if !settings_file::notifications(cx).shows(kind) {
            return;
        }
        let Some(index) = self.tab_index(tab_id) else {
            return;
        };
        let name = Self::tab_name(&self.tabs[index], cx);
        let notification = match notice {
            AgentNotice::NeedsAttention(reason) => Notification::warning(reason.map_or(
                sidebar::TabStatus::NeedsAttention.label(),
                WaitReason::label,
            ))
            .content(|_, _, cx| jump_key_tooltip(cx)),
            AgentNotice::Finished => Notification::info(sidebar::TabStatus::ReadyForReview.label()),
            AgentNotice::Exited(Some(0)) => Notification::success("Agent finished"),
            AgentNotice::Exited(Some(code)) => {
                Notification::error(format!("Agent exited with code {code}"))
            }
            AgentNotice::Exited(None) => Notification::error("Agent exited without an exit code"),
        };
        let workspace = cx.entity().downgrade();
        window.push_notification(
            notification
                .id1::<AgentNotice>(("agent-notice", tab_id as usize))
                .title(name)
                .delivery(NotificationDelivery::InApp)
                .on_click(move |_, window, cx| {
                    let _ = workspace.update(cx, |workspace, cx| {
                        if let Some(index) = workspace.tab_index(tab_id) {
                            workspace.activate(index, window, cx);
                        }
                    });
                }),
            cx,
        );
    }

    /// Go on with the default shell in tab `tab_id` once its agent exited, in the agent's last
    /// folder. The new session starts on an empty screen; the tab keeps its name, color, place
    /// and open file, and is saved as a shell from now on.
    fn fall_back_to_shell(&mut self, tab_id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.tab_index(tab_id) else {
            return;
        };
        // The default shell is this machine's: a remote agent's tab keeps its last screen.
        if self.tabs[index].spec.host.is_some() {
            return;
        }
        if let Some(hooks) = &self.hooks {
            hooks.remove_session(self.tabs[index].view.read(cx).id());
        }
        let Some(spec) = self.fallback_shell_spec(index, cx) else {
            return;
        };
        if let Err(err) = self.replace_tab_session(index, spec.clone(), window, cx) {
            log::error!("failed to start {}: {err}", launch_name(&spec));
            window.push_notification(
                Notification::error(format!("Failed to start {}: {err}", launch_name(&spec))),
                cx,
            );
            return;
        }
        // It reopens as a shell from now on.
        self.save_tabs(cx);
    }

    /// The default shell in tab `index`'s folder, on its host for a remote tab.
    fn fallback_shell_spec(&self, index: usize, cx: &App) -> Option<LaunchSpec> {
        let tab = &self.tabs[index];
        let view = tab.view.read(cx);
        let settings = settings_file::settings(cx);
        if let Some(host) = &tab.spec.host {
            let folder = view.remote_folder();
            return launcher::remote_spec(SessionKind::Shell, host, folder.as_deref(), settings)
                .ok();
        }
        let shell = launcher::default_shell(&self.launchers, settings.default_shell())?;
        // The child is gone: the last folder it reported, else the one it started in.
        shell.spec(view.current_folder(), settings.wsl_start_folder)
    }

    fn replace_tab_session(
        &mut self,
        index: usize,
        spec: LaunchSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> io::Result<()> {
        let tab_id = self.tabs[index].id;
        let (view, view_events) = self.start_session(tab_id, &spec, window, cx)?;
        self.swap_tab_view(index, view, view_events, spec, window, cx);
        Ok(())
    }

    /// Show `view` (a new session started from `spec`) in tab `index` instead of its
    /// current one, which ends: the tab keeps its name, color, place, open file and focus.
    fn swap_tab_view(
        &mut self,
        index: usize,
        view: Entity<TerminalView>,
        view_events: TabSubscriptions,
        spec: LaunchSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab_id = self.tabs[index].id;
        let old = self.tabs[index].view.clone();
        let had_focus = window
            .focused(cx)
            .is_some_and(|focus| old.read(cx).owns_focus(&focus, cx));
        self.move_palette_return(&old, &view, cx);
        // "Always for this tab" lasts until the tab closes, across its sessions.
        let clipboard = self.tabs[index].view.read(cx).clipboard_carry_over();
        view.update(cx, |view, _| view.set_clipboard_guard(clipboard));
        let tab = &mut self.tabs[index];
        if let Some(hooks) = &self.hooks {
            hooks.remove_session(tab.view.read(cx).id());
        }
        tab.view = view.clone();
        tab.spec = spec;
        tab._view_events = view_events;
        self.cards.forget(tab_id);
        if index != self.active || self.shows_page() {
            view.update(cx, |view, _| view.hide());
            self.sync_explorer(cx);
            cx.notify();
            return;
        }
        view.update(cx, |view, cx| view.show(cx));
        if had_focus {
            window.focus(&view.focus_handle(cx), cx);
        }
        self.sync_explorer(cx);
        cx.notify();
    }

    /// Show `path` in tab `tab_id`'s file viewer, opening the viewer when it is closed.
    fn open_file_in(
        &mut self,
        tab_id: u64,
        path: PathBuf,
        place: FilePlace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.tab_index(tab_id) else {
            return;
        };
        if let FileLinkAction::OpenExternally(path) = settings_file::file_panes(cx).file_link(&path)
        {
            Self::offer_external_open(path, window, cx);
            return;
        }
        // A page (settings, Git) hides the selected tab's viewer: the tab shows again, or the file
        // would open out of sight (the Settings row stays).
        if index == self.active && self.shows_page() {
            self.activate(index, window, cx);
        }
        let viewer = match &self.tabs[index].viewer {
            Some(viewer) => viewer.view.clone(),
            None => {
                let view = cx.new(|cx| FileViewer::new(window, cx));
                let events =
                    cx.subscribe_in(&view, window, move |workspace, _, event, window, cx| {
                        workspace.on_viewer_event(tab_id, event, window, cx);
                    });
                self.tabs[index].viewer = Some(TabViewer {
                    view: view.clone(),
                    _events: events,
                });
                view
            }
        };
        let folder = self.tabs[index].view.read(cx).current_folder();
        viewer.update(cx, |viewer, cx| {
            viewer.set_watch_root(folder);
            viewer.open_at(path, place, window, cx);
        });
        cx.notify();
    }

    /// The selected tab's file viewer, while it shows a file and a page (settings, Git) doesn't
    /// hide it (with the tab's terminal; the tab keeps its file and unsaved edits).
    fn active_viewer(&self, cx: &App) -> Option<Entity<FileViewer>> {
        if self.shows_page() {
            return None;
        }
        let viewer = &self.active_tab()?.viewer.as_ref()?.view;
        viewer.read(cx).is_open().then(|| viewer.clone())
    }

    /// Reopen the tabs saved when the window last closed, each in its last folder, with the
    /// same layout and selection. A tab that fails to start is left out and reported. The
    /// groups come back even when no tab does (none saved, or none started). Returns whether
    /// any tab opened.
    pub fn restore(
        &mut self,
        state: TabsState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut failures = Vec::new();
        let restarts = settings_file::workspace_features(cx).restarts_running_commands();
        let (layout, selected) = state.layout.filter_map_selected(state.selected, |saved| {
            let spec = tabs_file::launch_spec(&saved);
            match self.spawn_tab(spec.clone(), saved.meta, window, cx) {
                Ok(id) => {
                    if let Some(index) = self.tab_index(id) {
                        self.tabs[index].view.update(cx, |view, cx| {
                            view.restore_last_command(saved.last_command, cx);
                            if restarts && let Some(command) = saved.running_command {
                                view.restart_command(command, cx);
                            }
                            if let Some(conversation) = saved.conversation {
                                view.offer_resume(conversation, cx);
                            }
                        });
                    }
                    Some(id)
                }
                Err(err) => {
                    failures.push(format!("{}: {err}", launch_name(&spec)));
                    None
                }
            }
        });
        if !failures.is_empty() {
            let message = format!("Could not reopen {}", failures.join("; "));
            log::error!("{message}");
            // The notification layer is set up once the window's root view exists.
            cx.defer_in(window, move |_, window, cx| {
                window.push_notification(Notification::error(message), cx);
            });
        }
        self.layout = Layout::restore(layout);
        self.sync_order(cx);
        if self.tabs.is_empty() {
            return false;
        }
        let selected = selected.or_else(|| self.tabs.first().map(|tab| tab.id));
        for tab in self.tabs.iter().filter(|tab| Some(tab.id) != selected) {
            tab.view.update(cx, |view, _| view.hide());
        }
        if let Some(index) = selected.and_then(|id| self.tab_index(id)) {
            self.activate(index, window, cx);
        }
        true
    }

    /// The tabs as they are now, for reopening them at the next start. Nothing is saved when
    /// another instance owns the tabs (`instance_lock`) or "Restore previous tabs" is off.
    pub fn save_tabs(&self, cx: &App) {
        // "Restore previous tabs" off: tabs.json stays as it is (checked at every save, so
        // the switch applies at once and turning it on saves again from the next change).
        let features = settings_file::workspace_features(cx);
        if !self.tabs_writer.is_active() || !features.saves_tabs() {
            return;
        }
        let restarts = features.restarts_running_commands();
        let active = self.active_tab().map(|tab| tab.id);
        let (layout, selected) = self.layout.save_selected(active, |id| {
            // Remote tabs are not reopened yet (docs/remote.md).
            let tab = self
                .tabs
                .iter()
                .find(|tab| tab.id == id && tab.spec.host.is_none())?;
            let view = tab.view.read(cx);
            let mut saved =
                tabs_file::saved_tab(&tab.spec, view.current_folder(), tab.meta.clone());
            saved.last_command = view.last_command().map(str::to_owned);
            saved.conversation = view.conversation().map(str::to_owned);
            if restarts {
                saved.running_command = view.restartable_command().map(str::to_owned);
            }
            Some(saved)
        });
        self.tabs_writer.save(TabsState { layout, selected });
    }

    /// Save no tabs from now on: the tabs file holds tabs that couldn't be read or moved aside.
    pub fn stop_saving_tabs(&self) {
        self.tabs_writer.finish();
    }

    /// Queue the final UI snapshot behind earlier saves, then wait for the worker to stop.
    pub fn save_tabs_and_flush(&self, cx: &App) {
        self.save_tabs(cx);
        self.tabs_writer.finish();
    }

    /// Close the window from inside the app (the title bar button on Linux), saving the tabs
    /// and the window bounds first.
    fn close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_tabs_and_flush(cx);
        window_bounds::close(window, cx);
    }

    /// Open a tab right below the selected one, or show why it failed.
    pub fn open_tab_or_notify(
        &mut self,
        spec: LaunchSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_tab_in_or_notify(spec, self.below_selected(), window, cx);
    }

    /// Open the tab named on the command line after the restored ones: at the end of the top
    /// level, since the command line names a folder, not a group.
    pub fn open_requested_tab(
        &mut self,
        spec: LaunchSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_tab_in_or_notify(spec, NewTabPlace::End, window, cx);
    }

    fn open_tab_in_or_notify(
        &mut self,
        spec: LaunchSpec,
        place: NewTabPlace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_tab_once_or_notify(spec, Vec::new(), place, window, cx);
    }

    /// [`Self::open_tab_once`], an error toast when the tab doesn't start.
    fn open_tab_once_or_notify(
        &mut self,
        spec: LaunchSpec,
        first_start_args: Vec<String>,
        place: NewTabPlace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let program = launch_name(&spec).to_string();
        if let Err(err) = self.open_tab_once(spec, first_start_args, place, window, cx) {
            log::error!("failed to start {program}: {err}");
            window.push_notification(
                Notification::error(format!("Failed to start {program}: {err}")),
                cx,
            );
        }
    }

    /// Folder for new tabs: the selected tab's current one; with no tab, the last closed
    /// tab's; else the app's working directory.
    fn new_tab_folder(&self, cx: &App) -> Option<PathBuf> {
        if self.tabs.is_empty()
            && let Some(folder) = &self.last_closed_folder
        {
            return Some(folder.clone());
        }
        self.tab_folder(self.active, cx)
    }

    /// The tab's current folder, else the app's working directory.
    fn tab_folder(&self, index: usize, cx: &App) -> Option<PathBuf> {
        self.tabs
            .get(index)
            .and_then(|tab| tab.view.read(cx).current_folder())
            .or_else(|| std::env::current_dir().ok())
    }

    /// Whether a page (settings, Git or Merge Requests) shows in place of the selected tab.
    fn shows_page(&self) -> bool {
        self.settings.shows_page() || self.git.shows_page() || self.merge_requests.shows_page()
    }

    /// Hide what the terminal area shows before another page takes it: the page shown, else
    /// the selected tab's terminal.
    fn hide_shown_content(&mut self, cx: &mut Context<Self>) {
        if self.settings.shows_page() {
            self.settings.hide_page();
        } else if self.git.shows_page() {
            self.git.hide_page(cx);
        } else if self.merge_requests.shows_page() {
            self.merge_requests.hide_page(cx);
        } else if let Some(tab) = self.active_tab() {
            tab.view.update(cx, |view, _| view.hide());
        }
    }

    /// Where the keyboard goes while a page shows.
    fn page_focus(&self, cx: &App) -> Option<FocusHandle> {
        if self.settings.shows_page() {
            return Some(self.settings.focus().clone());
        }
        self.git.focus(cx).or_else(|| self.merge_requests.focus(cx))
    }

    /// The selected tab's host and its folder there, when it runs on another machine: agents
    /// and new shells opened from it start there too.
    fn remote_origin(&self, cx: &App) -> Option<(String, Option<String>)> {
        let tab = self.active_tab()?;
        let host = tab.spec.host.clone()?;
        Some((host, tab.view.read(cx).remote_folder()))
    }

    fn open_launcher(&mut self, launcher: &Launcher, window: &mut Window, cx: &mut Context<Self>) {
        // A shell picked by name is this machine's program: it opens here.
        if launcher.kind.agent().is_some()
            && let Some((host, folder)) = self.remote_origin(cx)
        {
            self.open_remote(launcher.kind, &host, folder.as_deref(), window, cx);
            return;
        }
        let folder = self.new_tab_folder(cx);
        self.open_launcher_in(launcher, folder, window, cx);
    }

    /// The name of the host the `+` menu's agents and default shell open on: the selected
    /// tab's, when it runs on another machine.
    fn remote_menu_host(&self, cx: &App) -> Option<String> {
        let (host, _) = self.remote_origin(cx)?;
        let hosts = &settings_file::settings(cx).remote_hosts;
        Some(hosts.label_for(&host).to_owned())
    }

    /// An entry of host `destination`'s `+` submenu: `kind` there, in the selected tab's
    /// folder when that tab runs on the same host (as the top-level entries), else the home
    /// folder.
    fn open_on_host(
        &mut self,
        kind: SessionKind,
        destination: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let origin = self.remote_origin(cx);
        let selected = origin
            .as_ref()
            .map(|(host, folder)| (host.as_str(), folder.as_deref()));
        let folder = settings_file::settings(cx)
            .remote_hosts
            .folder_on(destination, selected)
            .map(str::to_owned);
        self.open_remote(kind, destination, folder.as_deref(), window, cx);
    }

    /// "Open in folder…" of host `destination`'s `+` submenu: ask for a folder there and
    /// what to run in it, offering the selected tab's folder on that host, else the last
    /// answer.
    fn ask_open_in_folder(
        &mut self,
        destination: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<OpenInFolder> {
        let origin = self.remote_origin(cx);
        let selected = origin
            .as_ref()
            .map(|(host, folder)| (host.as_str(), folder.as_deref()));
        let hosts = &settings_file::settings(cx).remote_hosts;
        let request = open_in_folder::Request {
            destination: destination.to_owned(),
            label: hosts.label_for(destination).to_owned(),
            folder: hosts.offered_folder(destination, selected),
            kind: hosts
                .find(destination)
                .map_or(SessionKind::Shell, RemoteHost::last_kind),
        };
        OpenInFolder::open(cx.entity().downgrade(), request, window, cx)
    }

    /// The answer to "Open in folder…": remembered for the host, then opened there (an empty
    /// folder is the home folder).
    fn open_in_folder(
        &mut self,
        destination: &str,
        folder: &str,
        kind: SessionKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        settings_file::update(cx, |settings| {
            settings
                .remote_hosts
                .remember_launch(destination, folder, kind)
        });
        let folder = Some(folder.trim()).filter(|folder| !folder.is_empty());
        self.open_remote(kind, destination, folder, window, cx);
    }

    /// Open `kind` on `host`, in `folder` there.
    fn open_remote(
        &mut self,
        kind: SessionKind,
        host: &str,
        folder: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let settings = settings_file::settings(cx);
        match launcher::remote_spec(kind, host, folder, settings) {
            Ok(spec) => self.open_tab_or_notify(spec, window, cx),
            Err(error) => window.push_notification(
                Notification::error(format!(
                    "{} arguments: {error}",
                    launcher::remote_label(kind)
                )),
                cx,
            ),
        }
    }

    fn open_launcher_in(
        &mut self,
        launcher: &Launcher,
        folder: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match launcher.configured_spec(folder, settings_file::settings(cx)) {
            Ok(Some(spec)) => self.open_tab_or_notify(spec, window, cx),
            Ok(None) => {}
            Err(error) => window.push_notification(
                Notification::error(format!("{} arguments: {error}", launcher.label)),
                cx,
            ),
        }
    }

    /// Open the default shell (the `+` menu's first entry) in the selected tab's folder.
    /// From a remote tab: the host's default shell, in that tab's folder there.
    fn open_default_shell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((host, folder)) = self.remote_origin(cx) {
            let settings = settings_file::settings(cx);
            // A shell takes no user arguments: this cannot fail.
            if let Ok(spec) =
                launcher::remote_spec(SessionKind::Shell, &host, folder.as_deref(), settings)
            {
                self.open_tab_or_notify(spec, window, cx);
            }
            return;
        }
        self.open_default_shell_in(self.new_tab_folder(cx), window, cx);
    }

    fn open_default_shell_in(
        &mut self,
        folder: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let settings = settings_file::settings(cx);
        let Some(spec) = launcher::default_shell(&self.launchers, settings.default_shell())
            .map(|shell| shell.spec(folder, settings.wsl_start_folder))
        else {
            window.push_notification(Notification::error("No shell found"), cx);
            return;
        };
        if let Some(spec) = spec {
            self.open_tab_or_notify(spec, window, cx);
        }
    }

    /// Open another tab running what the tab runs, in its current folder and group.
    fn duplicate_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        let (mut spec, id) = (tab.spec.clone(), tab.id);
        spec.cwd = if spec.host.is_some() {
            // A folder on the host, where the copy runs too.
            tab.view
                .read(cx)
                .remote_folder()
                .map(PathBuf::from)
                .or(spec.cwd)
        } else {
            self.tab_folder(index, cx)
        };
        launcher::reopen_in_folder(&mut spec);
        self.open_tab_in_or_notify(spec, NewTabPlace::After(id), window, cx);
    }

    /// Select a tab and give its terminal the keyboard (see `select_tab`).
    fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self.select_tab(index, window, cx) {
            window.focus(&view.focus_handle(cx), cx);
        }
    }

    /// Select the tab selected before, as a browser's Back does.
    fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.tab_history.back().and_then(|id| self.tab_index(id)) {
            self.activate(index, window, cx);
        }
    }

    /// Select the tab left with Back.
    fn go_forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.tab_history.forward().and_then(|id| self.tab_index(id)) {
            self.activate(index, window, cx);
        }
    }

    /// Switch with the tab selected before; pressed again, it switches back.
    fn last_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.tab_history.last().and_then(|id| self.tab_index(id)) {
            self.activate(index, window, cx);
        }
    }

    /// Select a tab, expanding its group if it is collapsed and ending a search that hides it,
    /// without moving the keyboard. Returns the tab's view; `None` when there is no such tab.
    fn select_tab(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<TerminalView>> {
        let tab = self.tabs.get(index)?;
        let (id, view) = (tab.id, tab.view.clone());
        self.focus_empty_default = false;
        self.settings.hide_page();
        self.git.hide_page(cx);
        self.merge_requests.hide_page(cx);
        self.layout.reveal(id);
        self.clear_search_hiding(id, window, cx);
        if let Some(previous) = self.active_tab().filter(|_| self.active != index) {
            previous.view.update(cx, |view, _| view.hide());
        }
        self.active = index;
        self.tab_history.visit(id);
        view.update(cx, |view, cx| view.show(cx));
        self.sync_explorer(cx);
        cx.notify();
        Some(view)
    }

    /// Close a tab, ending its process, once the user agrees to drop the unsaved edits of its
    /// file viewer, if any. Closing the last tab leaves the empty state. Busy tabs were asked about
    /// already (`close_tab`).
    fn close_tab_checking_edits(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        let dirty_viewer = tab
            .viewer
            .as_ref()
            .map(|viewer| viewer.view.clone())
            .filter(|viewer| viewer.read(cx).is_dirty());
        let Some(viewer) = dirty_viewer else {
            self.remove_tab(index, window, cx);
            return;
        };
        let (tab_id, workspace) = (tab.id, cx.entity().downgrade());
        viewer.update(cx, |viewer, cx| {
            viewer.discard_then(window, cx, move |_, window, cx| {
                Self::defer_remove_tab(workspace.clone(), tab_id, window, cx);
            });
        });
    }

    fn defer_remove_tab(
        workspace: WeakEntity<Self>,
        tab_id: u64,
        window: &mut Window,
        cx: &mut App,
    ) {
        // Closing a tab updates its viewer, so wait until the viewer's update has ended.
        window.defer(cx, move |window, cx| {
            let _ = workspace.update(cx, |workspace, cx| {
                if let Some(index) = workspace.tab_index(tab_id) {
                    workspace.remove_tab(index, window, cx);
                    workspace.expect_lost_focus(cx);
                }
            });
        });
    }

    /// A tab closed once its question was answered. The dialog gives the keyboard back a moment
    /// later to what had it before, gone when that was in the tab (see `on_focus_lost`).
    fn expect_lost_focus(&mut self, cx: &mut Context<Self>) {
        self.dialog_closing = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DIALOG_CLOSE_TIME).await;
            let _ = this.update(cx, |workspace, _| workspace.dialog_closing = None);
        }));
    }

    /// What had the keyboard is not drawn anymore. Only after `expect_lost_focus`: any other
    /// dialog's closing passes here too, before it gives the keyboard back.
    fn on_focus_lost(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialog_closing.is_some() {
            self.focus_after_close(window, cx);
        }
    }

    /// Take a tab out; one behind the selected tab leaves the keyboard, the groups and the
    /// search as they are.
    fn remove_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let was_selected = index == self.active;
        let tab = self.tabs.remove(index);
        self.folded_subagents.remove(&tab.id);
        if let Some(hooks) = &self.hooks {
            hooks.remove_session(tab.view.read(cx).id());
        }
        // GPUI keeps a decoded image and its textures until told to drop them.
        if let Some(viewer) = &tab.viewer {
            viewer
                .view
                .update(cx, |viewer, cx| viewer.forget_image(window, cx));
        }
        self.layout.remove(tab.id);
        self.tab_history.remove(tab.id);
        self.cards.forget(tab.id);
        self.save_tabs(cx);
        if self.tabs.is_empty() {
            // The window stays with its groups and shows the empty state (or the settings
            // page, still open); the next new tab starts where this one was.
            self.last_closed_folder = tab.view.read(cx).current_folder();
            self.active = 0;
            self.focus_after_close(window, cx);
            cx.notify();
            return;
        }
        if index < self.active || self.active == self.tabs.len() {
            self.active -= 1;
        }
        if !was_selected {
            // The keyboard was in the tab that went (in its question's dialog, say).
            if window.focused(cx).is_none() {
                self.focus_after_close(window, cx);
            }
            cx.notify();
            return;
        }
        if self.shows_page() {
            // The page stays; the tab now selected under it (hidden, as every other tab) shows
            // when the page goes.
            self.sync_explorer(cx);
            self.focus_after_close(window, cx);
            cx.notify();
            return;
        }
        self.select_tab(self.active, window, cx);
        self.focus_after_close(window, cx);
    }

    /// Give the keyboard to what shows once a tab closed, unless a dialog has it: the question
    /// about another closing tab's unsaved edits.
    fn focus_after_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !window.has_active_dialog(cx) {
            self.focus_active(window, cx);
        }
    }

    fn active_tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }

    fn tab_index(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == id)
    }

    /// Put `tabs` back in sidebar order after the layout changed, keeping the same tab
    /// selected, and save the new layout.
    fn sync_order(&mut self, cx: &mut Context<Self>) {
        let active_id = self.active_tab().map(|tab| tab.id);
        let order = self.layout.tabs();
        self.tabs
            .sort_by_key(|tab| order.iter().position(|&id| id == tab.id));
        if let Some(index) = active_id.and_then(|id| self.tab_index(id)) {
            self.active = index;
        }
        self.save_tabs(cx);
        cx.notify();
    }

    /// Whether tab `tab_id`'s program title is on screen or read by it: a tab with its own name
    /// shows it only in its hover card, and the tab search matches it.
    fn shows_title(&self, tab_id: u64, cx: &App) -> bool {
        let own_name = self
            .tab_index(tab_id)
            .is_some_and(|index| self.tabs[index].meta.custom_name.is_some());
        !own_name || self.cards.is_shown(tab_id) || !self.search.query(cx).is_empty()
    }

    /// The name shown in the sidebar: the custom name, else the program's title.
    fn tab_name(tab: &Tab, cx: &App) -> String {
        tab.meta.display_name(tab.view.read(cx).name()).to_string()
    }

    /// The tab's own color, else its group's.
    fn tab_color(&self, tab: &Tab) -> Option<TabColor> {
        tab.meta
            .color
            .or_else(|| self.layout.group_of(tab.id).and_then(|group| group.color))
    }

    fn tab_menu_state(&self, id: u64, cx: &App) -> Option<TabMenuState> {
        let tab = &self.tabs[self.tab_index(id)?];
        let location = tab.view.read(cx).location();
        let own_group = self.layout.group_of(id).map(|group| group.id);
        Some(TabMenuState {
            can_reconnect: self.can_reconnect(id, cx),
            can_restart: self.can_restart(id, cx),
            can_mark_ready: tab.view.read(cx).can_mark_ready(),
            pinned: self.layout.is_pinned(id),
            has_custom_name: tab.meta.custom_name.is_some(),
            other_groups: self
                .layout
                .groups()
                .filter(|group| Some(group.id) != own_group)
                .map(|group| (group.id, group.name.clone().into()))
                .collect(),
            in_group: own_group.is_some(),
            has_branch: location.is_some_and(|location| location.head.is_some()),
            has_folder: location.is_some(),
            can_move_up: self.layout.can_move(id, Direction::Up),
            can_move_down: self.layout.can_move(id, Direction::Down),
            has_others_to_close: !self.layout.others_to_close(id).is_empty(),
            has_below_to_close: !self.layout.below_to_close(id).is_empty(),
            color: tab.meta.color,
        })
    }

    fn run_tab_command(
        &mut self,
        id: u64,
        command: TabCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.tab_index(id) else {
            return;
        };
        let location = self.tabs[index].view.read(cx).location().cloned();
        match command {
            TabCommand::Reconnect => self.reconnect(id, window, cx),
            // After the menu closed and gave the keyboard back to the old terminal, which
            // hands it to the new one.
            TabCommand::Restart => cx.defer_in(window, move |workspace, window, cx| {
                workspace.restart_tab(id, window, cx);
            }),
            TabCommand::MarkReady => self.mark_ready(index, cx),
            TabCommand::Duplicate => self.duplicate_tab(index, window, cx),
            TabCommand::TogglePin => {
                self.layout.toggle_pin(id);
                self.sync_order(cx);
            }
            TabCommand::NewGroup => {
                if let Some(group) = self.layout.new_group_with(id, NEW_GROUP_NAME) {
                    self.sync_order(cx);
                    self.start_rename(RenameTarget::Group(group), RenameOrigin::Menu, window, cx);
                }
            }
            TabCommand::MoveToGroup(group) => {
                self.layout.move_to_group(id, group);
                self.sync_order(cx);
            }
            TabCommand::RemoveFromGroup => {
                self.layout.remove_from_group(id);
                self.sync_order(cx);
            }
            TabCommand::CopyBranch => {
                if let Some(head) = location.and_then(|location| location.head) {
                    copy_text(head.name().to_string(), cx);
                }
            }
            TabCommand::CopyTitle => {
                copy_text(self.tabs[index].view.read(cx).name().to_string(), cx)
            }
            TabCommand::CopyFolder => {
                if let Some(location) = location {
                    copy_text(location.folder.display().to_string(), cx);
                }
            }
            TabCommand::Rename => {
                self.start_rename(RenameTarget::Tab(id), RenameOrigin::Menu, window, cx)
            }
            TabCommand::ResetName => {
                // An open editor for this tab would put the old name back when committed.
                if self
                    .renaming
                    .as_ref()
                    .is_some_and(|rename| rename.target == RenameTarget::Tab(id))
                {
                    self.cancel_rename(window, cx);
                }
                self.tabs[index].meta.reset_name();
                self.save_tabs(cx);
                cx.notify();
            }
            TabCommand::Move(direction) => {
                self.layout.move_tab(id, direction);
                self.sync_order(cx);
            }
            TabCommand::Close => self.close_tab(index, window, cx),
            TabCommand::CloseOthers => {
                let others = self.layout.others_to_close(id);
                self.activate(index, window, cx);
                self.close_tabs(others, window, cx);
            }
            TabCommand::CloseBelow => {
                let below = self.layout.below_to_close(id);
                self.close_tabs(below, window, cx);
            }
            TabCommand::SetColor(color) => {
                self.tabs[index].meta.color = color;
                self.save_tabs(cx);
                cx.notify();
            }
        }
    }

    /// Mark a tab Ready for review again. The user asked for it, so the window does not ask
    /// for attention: the tab's status is recorded as already seen by `sync_window`.
    fn mark_ready(&mut self, index: usize, cx: &mut Context<Self>) {
        let tab = &self.tabs[index];
        let id = tab.id;
        tab.view
            .update(cx, |view, cx| view.mark_ready_for_review(cx));
        self.record_status_seen(id, cx);
    }

    /// Record tab `tab_id`'s status as already seen by `sync_window`, which then asks the OS
    /// for no attention over a change the user made.
    fn record_status_seen(&mut self, tab_id: u64, cx: &App) {
        let Some(tab) = self.tabs.iter().find(|tab| tab.id == tab_id) else {
            return;
        };
        let status = tab.view.read(cx).tab_status();
        let seen = self
            .window_statuses
            .iter_mut()
            .find(|(id, _)| *id == tab_id);
        if let Some((_, recorded)) = seen {
            *recorded = status;
        }
    }

    fn group_menu_state(&self, id: GroupId) -> Option<GroupMenuState> {
        let group = self.layout.group(id)?;
        Some(GroupMenuState {
            collapsed: group.collapsed,
            tab_count: group.tabs().len(),
            can_move_up: self.layout.can_move_group(id, Direction::Up),
            can_move_down: self.layout.can_move_group(id, Direction::Down),
            color: group.color,
        })
    }

    fn run_group_command(
        &mut self,
        id: GroupId,
        command: GroupCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(group) = self.layout.group_mut(id) else {
            return;
        };
        match command {
            GroupCommand::Rename => {
                self.start_rename(RenameTarget::Group(id), RenameOrigin::Menu, window, cx)
            }
            GroupCommand::ToggleCollapsed => {
                group.collapsed = !group.collapsed;
                self.save_tabs(cx);
                cx.notify();
            }
            GroupCommand::Move(direction) => {
                self.layout.move_group(id, direction);
                self.sync_order(cx);
            }
            GroupCommand::CloseTabs => {
                let tabs = group.tabs().to_vec();
                self.close_tabs(tabs, window, cx);
            }
            GroupCommand::Delete => {
                self.layout.delete_group(id);
                self.sync_order(cx);
            }
            GroupCommand::SetColor(color) => {
                group.color = color;
                self.save_tabs(cx);
                cx.notify();
            }
        }
    }

    /// Collapse or expand a group from its header. Not while searching: groups then show
    /// expanded whatever their state, so the change would only appear once the search ends.
    fn toggle_group(&mut self, id: GroupId, cx: &mut Context<Self>) {
        if !self.search.query(cx).is_empty() {
            return;
        }
        if let Some(group) = self.layout.group_mut(id) {
            group.collapsed = !group.collapsed;
            self.save_tabs(cx);
            cx.notify();
        }
    }

    /// Edit a name in place: Enter keeps it, so does clicking elsewhere once it was changed,
    /// Escape cancels. `origin`:
    /// where the keyboard goes afterwards (see `end_rename`).
    fn start_rename(
        &mut self,
        target: RenameTarget,
        origin: RenameOrigin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = match target {
            RenameTarget::Tab(id) => self
                .tab_index(id)
                .map(|index| Self::tab_name(&self.tabs[index], cx)),
            RenameTarget::Group(id) => self.layout.group(id).map(|group| group.name.clone()),
        };
        let Some(name) = name else {
            return;
        };
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name.clone()));
        input.update(cx, |input, cx| {
            input.select_all(window, cx);
            input.focus(window, cx);
        });
        let events = cx.subscribe_in(
            &input,
            window,
            |workspace, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => workspace.commit_rename(window, cx),
                InputEvent::Blur => workspace.leave_rename(window, cx),
                _ => {}
            },
        );
        self.renaming = Some(Rename {
            target,
            origin,
            shown: name,
            input,
            return_focus: None,
            _events: events,
        });
        cx.notify();
    }

    /// The editor lost the keyboard: keep the name typed. Nothing typed is no rename: it would
    /// make the program's title of the moment the tab's own name.
    fn leave_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let unchanged = self
            .renaming
            .as_ref()
            .is_some_and(|rename| rename.input.read(cx).value().as_str() == rename.shown);
        if unchanged {
            self.cancel_rename(window, cx);
        } else {
            self.commit_rename(window, cx);
        }
    }

    fn commit_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rename) = self.renaming.take() else {
            return;
        };
        let name = rename.input.read(cx).value();
        match rename.target {
            RenameTarget::Tab(id) => {
                if let Some(index) = self.tab_index(id) {
                    self.tabs[index].meta.rename(&name);
                }
            }
            RenameTarget::Group(id) => {
                if let Some(group) = self.layout.group_mut(id) {
                    group.rename(&name);
                }
            }
        }
        self.save_tabs(cx);
        self.end_rename(&rename, window, cx);
    }

    fn cancel_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(rename) = self.renaming.take() {
            self.end_rename(&rename, window, cx);
        }
    }

    /// Give the keyboard back once the editor is gone: to the selected terminal, or to the tab
    /// list for a rename started there. A click elsewhere (the editor lost the keyboard to
    /// another element) keeps the keyboard where the click put it in that case.
    fn end_rename(&mut self, rename: &Rename, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        match rename.origin {
            RenameOrigin::Menu => {
                self.focus_active(window, cx);
                return;
            }
            RenameOrigin::Palette => {
                match rename.return_focus.clone() {
                    Some(focus) => window.focus(&focus, cx),
                    None => self.focus_active(window, cx),
                }
                return;
            }
            RenameOrigin::TabList => {}
        }
        let editor_focused = rename.input.read(cx).focus_handle(cx).is_focused(window);
        if editor_focused || window.focused(cx).is_none() {
            self.return_to_tab_list(window, cx);
        }
    }

    /// The name editor for `target`, when it is being renamed.
    fn name_editor(&self, target: RenameTarget, cx: &mut Context<Self>) -> Option<AnyElement> {
        let rename = self
            .renaming
            .as_ref()
            .filter(|rename| rename.target == target)?;
        let editor =
            div()
                .flex_1()
                .min_w_0()
                // Keep clicks inside the editor from reaching the row, which would move focus.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_action(cx.listener(|workspace, _: &Escape, window, cx| {
                    workspace.cancel_rename(window, cx)
                }))
                .child(Input::new(&rename.input).xsmall());
        Some(editor.into_any_element())
    }

    /// Each tab's attention, in sidebar order.
    fn attention(&self, cx: &App) -> Vec<Option<Attention>> {
        self.tabs
            .iter()
            .map(|tab| tab.view.read(cx).tab_status().attention())
            .collect()
    }

    /// The tab shown, left out of the attention count and jump: none while a page
    /// hides the selected tab.
    fn current_index(&self) -> Option<usize> {
        (!self.shows_page() && self.active < self.tabs.len()).then_some(self.active)
    }

    /// Select the next other tab needing attention; with none, the next one with a finished turn.
    fn jump_to_attention(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = next_attention(&self.attention(cx), self.current_index()) {
            self.activate(index, window, cx);
        }
    }

    /// Keep the window's title and the OS attention request in step with the tabs. Runs on
    /// every notify of the workspace: selecting a tab, renaming one, showing a page and a tab's
    /// status or title changing (`TabChanged`, `TitleChanged`) all notify it, also while the
    /// window is hidden.
    fn sync_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.any_tab_turned_to_want_user(cx) {
            self.request_attention(window, cx);
        }
        self.sync_window_title(window, cx);
    }

    /// Record each tab's status; whether one turned to want the user since the last call.
    fn any_tab_turned_to_want_user(&mut self, cx: &App) -> bool {
        let statuses: Vec<(u64, TabStatus)> = self
            .tabs
            .iter()
            .map(|tab| (tab.id, tab.view.read(cx).tab_status()))
            .collect();
        let previous = std::mem::replace(&mut self.window_statuses, statuses);
        self.window_statuses.iter().any(|&(id, after)| {
            previous
                .iter()
                .find(|&&(seen, _)| seen == id)
                .is_some_and(|&(_, before)| after.wants_user_after(before))
        })
    }

    /// Ask the OS to flag the window, unless the user already looks at the tabs or turned the
    /// agent status notifications off. The platform ignores the request while the window is
    /// active (X11, Windows) and withdraws it when the window activates.
    fn request_attention(&mut self, window: &mut Window, cx: &App) {
        let tabs_in_view = window.is_window_active() && !self.shows_page();
        if tabs_in_view || !settings_file::notifications(cx).shows(ToastKind::AgentStatus) {
            return;
        }
        window.request_attention();
        #[cfg(test)]
        {
            self.attention_requests += 1;
        }
    }

    fn sync_window_title(&mut self, window: &mut Window, cx: &App) {
        let attention: Vec<Option<Attention>> = self
            .window_statuses
            .iter()
            .map(|(_, status)| status.attention())
            .collect();
        let tab_name = self
            .active_tab()
            .map(|tab| tab.meta.display_name(tab.view.read(cx).name()));
        let subject = self.title_subject(tab_name);
        let title = window_title(about::APP_NAME, subject, waiting_count(&attention, None));
        if title == self.window_title {
            return;
        }
        window.set_window_title(&title);
        self.window_title = title;
    }

    /// What the title names: the page shown, else the selected tab.
    fn title_subject<'a>(&self, tab_name: Option<&'a str>) -> TitleSubject<'a> {
        if self.settings.shows_page() {
            return TitleSubject::Page("Settings");
        }
        if self.git.shows_page() {
            return TitleSubject::Page("Git");
        }
        if self.merge_requests.shows_page() {
            return TitleSubject::Page("Merge Requests");
        }
        tab_name.map_or(TitleSubject::Nothing, TitleSubject::Tab)
    }

    /// How many other tabs than the selected one wait for a permission decision or an answer.
    fn attention_count(&self, cx: &App) -> usize {
        waiting_count(&self.attention(cx), self.current_index())
    }

    fn cycle(&mut self, direction: Direction, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.tabs.len();
        if count == 0 {
            return;
        }
        let next = match direction {
            Direction::Down => (self.active + 1) % count,
            Direction::Up => (self.active + count - 1) % count,
        };
        self.activate(next, window, cx);
    }

    fn on_hook_message(&mut self, message: HookMessage, cx: &mut Context<Self>) {
        let Some(tab) = self
            .tabs
            .iter()
            .find(|tab| tab.view.read(cx).id() == message.session)
        else {
            return;
        };
        tab.view.update(cx, |view, cx| {
            view.apply_report(&message.report, message.at, cx)
        });
    }

    fn toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sidebar_visible = !self.sidebar_visible;
        // A hidden list can't keep the keyboard: no key would reach anything.
        if !self.sidebar_visible && self.tab_list.focus.is_focused(window) {
            self.focus_active(window, cx);
        }
        cx.notify();
    }

    /// Whether the explorer is on screen: a page (settings, Git) and the empty state (no tab) hide
    /// it (and its divider) without turning it off, so it comes back as it was (width,
    /// folder, expanded folders).
    fn explorer_shown(&self) -> bool {
        self.explorer_visible && !self.shows_page() && !self.tabs.is_empty()
    }

    /// The explorer button and shortcut: hide or show the explorer; while a page
    /// shows, go back to the selected tab with the explorer shown. With no tab, only the
    /// remembered state changes (it shows with the next tab).
    fn press_explorer_toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shows_page() && !self.tabs.is_empty() {
            self.show_explorer(window, cx);
            return;
        }
        self.toggle_explorer(cx);
    }

    /// Turn the explorer on in sight (the button or shortcut on a page, "Reveal
    /// folder"): leaves the page first (its row stays).
    fn show_explorer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !settings_file::file_panes(cx).allows(PaneEntry::ToggleExplorer) {
            return;
        }
        if self.shows_page() {
            self.activate(self.active, window, cx);
        }
        if !self.explorer_visible {
            self.toggle_explorer(cx);
        }
    }

    fn toggle_explorer(&mut self, cx: &mut Context<Self>) {
        if !settings_file::file_panes(cx).allows(PaneEntry::ToggleExplorer) {
            return;
        }
        self.explorer_visible = !self.explorer_visible;
        if self.explorer_visible {
            self.sync_explorer(cx);
        } else {
            // Drop the watches while hidden; showing it again reads the folders afresh.
            self.explorer.update(cx, |explorer, cx| {
                explorer.set_root(None, CdAvailability::Unavailable, cx)
            });
        }
        cx.notify();
    }

    /// Point the explorer at the selected tab's folder, as of its last tab change (switch,
    /// title change, end of an output burst: around `cd`), while it shows. With no tab it
    /// keeps its folder, hidden, until the next tab.
    fn sync_explorer(&mut self, cx: &mut Context<Self>) {
        if !self.explorer_visible {
            return;
        }
        let Some(tab) = self.active_tab() else {
            return;
        };
        let view = tab.view.read(cx);
        let root = view
            .location()
            .map(|location| location.folder.clone())
            .or_else(|| view.current_folder());
        // Typing `cd` into a running program would feed it keys.
        let cd = if view.kind() == SessionKind::Shell && view.at_prompt() {
            CdAvailability::Available
        } else {
            CdAvailability::Unavailable
        };
        self.explorer
            .update(cx, |explorer, cx| explorer.set_root(root, cd, cx));
    }

    /// With the panes off, a file link asks whether to open the file with the system's
    /// handler (a program or script there may run, so it is not done unasked).
    fn offer_external_open(path: PathBuf, window: &mut Window, cx: &mut App) {
        let name = format!("\"{}\"", path.display());
        window.open_alert_dialog(cx, move |alert, _, _| {
            let path = path.clone();
            alert
                .title("Open externally?")
                .description(format!(
                    "The file explorer and viewer are off. Open {name} with the system's \
                     default application?"
                ))
                .ok_text("Open externally")
                .show_cancel(true)
                .on_ok(move |_, _, cx| {
                    cx.open_with_system(&path);
                    true
                })
        });
    }

    /// Tab `id`'s file viewer, if it has one.
    fn viewer_of(&self, id: u64) -> Option<Entity<FileViewer>> {
        let tab = &self.tabs[self.tab_index(id)?];
        tab.viewer.as_ref().map(|viewer| viewer.view.clone())
    }

    /// The ids of tabs whose viewer shows a file with unsaved edits.
    fn unsaved_viewer_tabs(&self, cx: &App) -> Vec<u64> {
        self.tabs
            .iter()
            .filter(|tab| {
                tab.viewer
                    .as_ref()
                    .is_some_and(|viewer| viewer.view.read(cx).is_dirty())
            })
            .map(|tab| tab.id)
            .collect()
    }

    /// Shows or drops the performance readout as its switch says; dropping it ends its
    /// refreshes (and the process's sampler with the last readout).
    fn apply_perf_readout_setting(&mut self, cx: &mut Context<Self>) {
        let wanted = settings_file::performance_readout(cx);
        if wanted == self.perf_readout.is_some() {
            return;
        }
        self.perf_readout = wanted.then(|| PerfReadoutHandle::new(cx));
        cx.notify();
    }

    /// Settings changed: show or drop the file panes to match the switch. Turning it off with
    /// unsaved edits puts the switch back on and asks (see `refuse_file_panes_off`).
    fn apply_file_panes_setting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = settings_file::file_panes(cx).panes_enabled();
        let shown = self.file_panes_on;
        let unsaved = if shown && !wanted {
            self.unsaved_viewer_tabs(cx)
        } else {
            Vec::new()
        };
        match pane_change(shown, wanted, unsaved.len()) {
            PaneChange::Unchanged => {}
            PaneChange::Show => {
                self.file_panes_on = true;
                cx.notify();
            }
            PaneChange::Hide => self.drop_file_panes(window, cx),
            PaneChange::ResolveEdits => self.refuse_file_panes_off(unsaved, window, cx),
        }
    }

    /// The page's switch (or a hand edit) already wrote "off": write "on" back (settings.json
    /// is off for a moment, see planning/backlog.md) and start the discard questions, unless a
    /// chain of them is already waiting for answers.
    fn refuse_file_panes_off(
        &mut self,
        unsaved: Vec<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        settings_file::update(cx, |settings| {
            settings.file_panes = FeatureSwitch::new(true);
        });
        if self.file_panes_off_pending {
            return;
        }
        self.file_panes_off_pending = true;
        Self::confirm_next(cx.entity().downgrade(), unsaved, window, cx);
    }

    fn confirm_next(
        workspace: WeakEntity<Self>,
        unsaved: Vec<u64>,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.defer(cx, move |window, cx| {
            Self::confirm_file_panes_off(workspace, unsaved, window, cx);
        });
    }

    /// Ask, with the viewer's own discard prompt, about each unsaved file in turn. Cancel
    /// anywhere leaves everything as it was; after the last answer the switch goes off.
    fn confirm_file_panes_off(
        workspace: WeakEntity<Self>,
        mut unsaved: Vec<u64>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(tab_id) = unsaved.pop() else {
            Self::finish_file_panes_off(&workspace, window, cx);
            return;
        };
        let _ = workspace.update(cx, |workspace, cx| {
            workspace.ask_to_discard(tab_id, unsaved, window, cx);
        });
    }

    /// Every edit may go: drop the panes and write the switch off. The chain is over.
    fn finish_file_panes_off(workspace: &WeakEntity<Self>, window: &mut Window, cx: &mut App) {
        let alive = workspace.update(cx, |workspace, cx| {
            workspace.file_panes_off_pending = false;
            workspace.drop_file_panes(window, cx);
        });
        if alive.is_err() {
            return;
        }
        settings_file::update(cx, |settings| {
            settings.file_panes = FeatureSwitch::new(false);
        });
    }

    /// One step of the chain: the tab's discard prompt, then the next file. A tab closed
    /// meanwhile is skipped.
    fn ask_to_discard(
        &mut self,
        tab_id: u64,
        rest: Vec<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let weak = cx.entity().downgrade();
        let viewer = self
            .tab_index(tab_id)
            .and_then(|index| self.tabs[index].viewer.as_ref())
            .map(|viewer| viewer.view.clone());
        let Some(viewer) = viewer else {
            Self::confirm_next(weak, rest, window, cx);
            return;
        };
        let cancelled = weak.clone();
        viewer.update(cx, |viewer, cx| {
            viewer.discard_then_or(
                window,
                cx,
                move |_, window, cx| {
                    Self::confirm_next(weak.clone(), rest.clone(), window, cx);
                },
                move |cx| {
                    let _ = cancelled.update(cx, |workspace, _| {
                        workspace.file_panes_off_pending = false;
                    });
                },
            );
        });
    }

    /// Hide both panes and stop their work: the explorer loses its folder (and watches), the
    /// viewers go with their files and watches. Widths stay in the settings.
    fn drop_file_panes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.file_panes_on = false;
        self.explorer_visible = false;
        self.explorer.update(cx, |explorer, cx| {
            explorer.set_root(None, CdAvailability::Unavailable, cx)
        });
        for tab in &mut self.tabs {
            if let Some(viewer) = tab.viewer.take() {
                viewer
                    .view
                    .update(cx, |viewer, cx| viewer.forget_image(window, cx));
            }
        }
        if !self.shows_page() {
            self.focus_active(window, cx);
        }
        cx.notify();
    }

    fn on_explorer_event(
        &mut self,
        _: &Entity<FileExplorer>,
        event: &ExplorerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ExplorerEvent::Close => self.toggle_explorer(cx),
            ExplorerEvent::CdTo(folder) => {
                self.change_active_folder(folder, window, cx);
            }
            ExplorerEvent::OpenTab(folder, agent) => {
                let Some(agent) = agent else {
                    self.open_default_shell_in(Some(folder.clone()), window, cx);
                    return;
                };
                self.open_launcher_in(agent, Some(folder.clone()), window, cx);
            }
            ExplorerEvent::EditEnded => self.focus_active(window, cx),
            ExplorerEvent::Deleted(entry) => self.close_deleted_viewers(entry, window, cx),
            ExplorerEvent::Renamed(entry) => self.follow_renamed_viewers(entry, window, cx),
            ExplorerEvent::RevealOutside(folder) => {
                let message = format!("{} is outside the explorer's folder", folder.display());
                window.push_notification(Notification::info(message), cx);
            }
            ExplorerEvent::OpenFile(path) => {
                if let Some(id) = self.active_tab().map(|tab| tab.id) {
                    self.open_file_in(id, path.clone(), FilePlace::default(), window, cx);
                }
            }
        }
    }

    fn change_active_folder(
        &mut self,
        folder: &std::path::Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            self.focus_active(window, cx);
            return;
        };
        // A command may have started since the explorer last synchronized.
        if !tab.view.read(cx).at_prompt() {
            return;
        }
        if let Err(err) = tab.view.update(cx, |view, cx| view.change_dir(folder, cx)) {
            window.push_notification(Notification::error(err.to_string()), cx);
            return;
        }
        self.focus_active(window, cx);
    }

    fn on_viewer_event(
        &mut self,
        tab_id: u64,
        event: &ViewerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ViewerEvent::Opened => cx.notify(),
            // The settings page reads the file again (its load error may be fixed).
            ViewerEvent::Saved(path) if settings_file::is_file(cx, path) => {
                settings_file::reload(cx);
            }
            ViewerEvent::Saved(_) => {}
            ViewerEvent::RevealFolder(folder) => {
                self.show_explorer(window, cx);
                let folder = folder.clone();
                self.explorer
                    .update(cx, |explorer, cx| explorer.reveal(folder, cx));
            }
            ViewerEvent::Closed => {
                // Only this tab's viewer closes; the next file opened gets a new one.
                let index = self.tab_index(tab_id);
                if let Some(index) = index {
                    self.tabs[index].viewer = None;
                }
                // A background tab's viewer closes when its file was deleted while a question
                // about it was open: the selected tab keeps the keyboard.
                if index == Some(self.active) {
                    self.focus_active(window, cx);
                }
                cx.notify();
            }
        }
    }

    /// The width the sidebar and the explorer take from the row of panes.
    fn fixed_panes_width(&self, cx: &App) -> f32 {
        let explorer = if self.explorer_shown() {
            self.explorer_width(cx)
        } else {
            0.
        };
        self.sidebar_width() + explorer
    }

    fn sidebar_width(&self) -> f32 {
        if self.sidebar_visible {
            SIDEBAR_WIDTH
        } else {
            0.
        }
    }

    /// The file viewer's share of the free width: the one being dragged, else the saved one
    /// (which follows the settings file when it is reloaded).
    fn viewer_fraction(&self, cx: &App) -> f32 {
        self.viewer_drag
            .current(|| settings_file::settings(cx).file_viewer_fraction.get())
    }

    /// Follow a divider drag in memory only: [`Self::end_divider_drag`] saves it. A window too
    /// narrow for both panes keeps the saved width (the divider can't move).
    fn drag_divider(&mut self, event: &DragMoveEvent<ViewerDivider>, cx: &mut Context<Self>) {
        let row = event.bounds;
        let x = f32::from(event.event.position.x - row.origin.x);
        let Some(fraction) =
            pane_width::fraction_at(x, f32::from(row.size.width), self.fixed_panes_width(cx))
        else {
            return;
        };
        if self.viewer_drag.follow(fraction, self.viewer_fraction(cx)) {
            cx.notify();
        }
    }

    /// The explorer's width in pixels: the one being dragged, else the saved one.
    fn explorer_width(&self, cx: &App) -> f32 {
        self.explorer_drag
            .current(|| settings_file::settings(cx).file_explorer_width)
            .get()
    }

    /// Follow a drag of the explorer's edge in memory only, like [`Self::drag_divider`].
    fn drag_explorer_edge(
        &mut self,
        event: &DragMoveEvent<ExplorerDivider>,
        cx: &mut Context<Self>,
    ) {
        let x = f32::from(event.event.position.x - event.bounds.origin.x);
        let width = ExplorerWidth::at(x, self.sidebar_width());
        let shown = ExplorerWidth::new(self.explorer_width(cx));
        if self.explorer_drag.follow(width, shown) {
            cx.notify();
        }
    }

    /// On any mouse button release: save the width a divider drag left, once per drag.
    fn end_divider_drag(&mut self, cx: &mut Context<Self>) {
        self.viewer_drag.finish(cx);
        self.explorer_drag.finish(cx);
    }

    fn save_explorer_width(width: ExplorerWidth, cx: &mut App) {
        settings_file::save_layout(cx, |settings| settings.file_explorer_width = width);
    }

    /// The explorer in a box of its width, with a strip on its right edge: drag it to resize
    /// the explorer, double-click it for the default width.
    fn explorer_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let hovered = cx.theme().border;
        div()
            .relative()
            .flex_none()
            .w(px(self.explorer_width(cx)))
            .h_full()
            // Cached, as the terminal: it draws again when it notifies, on a focus or window
            // change and when its bounds change.
            .child(
                self.explorer
                    .clone()
                    .cached(StyleRefinement::default().size_full()),
            )
            .child(
                div()
                    .id("explorer-divider")
                    // Keeps presses on the strip from reaching the explorer rows under it.
                    .occlude()
                    .absolute()
                    .top_0()
                    .right_0()
                    .h_full()
                    .w(px(DIVIDER_WIDTH))
                    .hover(move |style| style.bg(hovered))
                    .cursor(CursorStyle::ResizeLeftRight)
                    .on_drag(ExplorerDivider, |_, _, _, cx| cx.new(|_| ExplorerDivider))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|workspace, event: &MouseDownEvent, _, cx| {
                            if event.click_count == 2 {
                                workspace.explorer_drag.reset(ExplorerWidth::default(), cx);
                            }
                        }),
                    ),
            )
    }

    fn save_viewer_fraction(fraction: f32, cx: &mut App) {
        settings_file::save_layout(cx, |settings| {
            settings.file_viewer_fraction = ViewerFraction::new(fraction);
        });
    }

    /// The strip on the viewer's left edge: drag it to resize the viewer, double-click it for
    /// the default width.
    fn viewer_divider(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, hovered) = (theme.background, theme.border);
        div()
            .id("viewer-divider")
            .flex_none()
            .w(px(DIVIDER_WIDTH))
            .h_full()
            .bg(background)
            .hover(move |style| style.bg(hovered))
            .cursor(CursorStyle::ResizeLeftRight)
            .on_drag(ViewerDivider, |_, _, _, cx| cx.new(|_| ViewerDivider))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|workspace, event: &MouseDownEvent, _, cx| {
                    if event.click_count == 2 {
                        workspace.viewer_drag.reset(DEFAULT_VIEWER_FRACTION, cx);
                    }
                }),
            )
    }

    /// Give the keyboard to the selected tab's terminal, or to the page (settings, Git) while it
    /// shows, or to the empty state while no tab is open.
    fn focus_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(focus) = self.page_focus(cx) {
            window.focus(&focus, cx);
            return;
        }
        let Some(tab) = self.active_tab() else {
            self.focus_empty_state(window, cx);
            return;
        };
        window.focus(&tab.view.focus_handle(cx), cx);
    }

    fn close_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.shows_page() {
            self.close_settings(window, cx);
            return;
        }
        if self.git.shows_page() {
            self.close_git(window, cx);
            return;
        }
        if self.merge_requests.shows_page() {
            self.close_merge_requests(window, cx);
            return;
        }
        self.close_tab(self.active, window, cx);
    }

    fn sidebar_toggle(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (icon, label) = if self.sidebar_visible {
            (IconName::PanelLeftClose, "Hide sidebar")
        } else {
            (IconName::PanelLeftOpen, "Show sidebar")
        };
        Button::new("toggle-sidebar")
            .icon(icon)
            .ghost()
            .small()
            .tooltip(shortcuts::with_shortcut(label, &ToggleSidebar, cx))
            .on_click(cx.listener(|workspace, _, window, cx| workspace.toggle_sidebar(window, cx)))
    }

    fn explorer_toggle(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let label = if self.explorer_shown() {
            "Hide explorer"
        } else {
            "Show explorer"
        };
        Button::new("toggle-explorer")
            .icon(Icon::empty().path(FILES_ICON))
            .ghost()
            .small()
            .selected(self.explorer_shown())
            .tooltip(shortcuts::with_shortcut(label, &ToggleExplorer, cx))
            .on_click(
                cx.listener(|workspace, _, window, cx| workspace.press_explorer_toggle(window, cx)),
            )
    }
}

fn copy_text(text: String, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text));
}

impl Focusable for WorkspaceView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        if let Some(focus) = self.page_focus(cx) {
            return focus;
        }
        match self.active_tab() {
            Some(tab) => tab.view.focus_handle(cx),
            None => self.empty_focus.clone(),
        }
    }
}

impl Render for WorkspaceView {
    #[expect(clippy::too_many_lines, reason = "split when next changed")]
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame_probe = self
            .perf_readout
            .as_ref()
            .map(|readout| readout.frame_probe(Instant::now()));
        self.hold_hover_cards(window, cx);
        let active = self
            .active_tab()
            .filter(|_| !self.shows_page())
            .map(|tab| tab.view.clone());
        let git_page = self.git.shown_page();
        let merge_requests_page = self.merge_requests.shown_page();
        let empty_state = (self.tabs.is_empty() && !self.shows_page())
            .then(|| self.render_empty_state(window, cx));
        let file_button = if self.tabs.is_empty() && settings_file::file_panes(cx).panes_enabled() {
            SettingsFileButton::NeedsTab
        } else {
            SettingsFileButton::Opens
        };
        let file_panes = settings_file::file_panes(cx);
        let viewer = self.active_viewer(cx);
        let viewer_width = pane_width::viewer_width(
            self.viewer_fraction(cx),
            f32::from(window.viewport_size().width),
            self.fixed_panes_width(cx),
        );
        self.spinner_clock.begin_frame();
        let sidebar = self
            .sidebar_visible
            .then(|| self.render_sidebar(window, cx).into_any_element());
        self.spinner_clock.end_frame(cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .key_context(KEY_CONTEXT)
            // Capture handlers propagate by default; consume workspace shortcuts before
            // the terminal can translate them into control bytes.
            .capture_action(cx.listener(|workspace, _: &NextTab, window, cx| {
                workspace.cycle(Direction::Down, window, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|workspace, _: &PreviousTab, window, cx| {
                workspace.cycle(Direction::Up, window, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|workspace, _: &NewTab, window, cx| {
                workspace.open_default_shell(window, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|workspace, _: &DuplicateTab, window, cx| {
                workspace.duplicate_tab(workspace.active, window, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|workspace, _: &CloseTab, window, cx| {
                workspace.close_active(window, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|workspace, _: &ToggleSidebar, window, cx| {
                workspace.toggle_sidebar(window, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|workspace, _: &ToggleExplorer, window, cx| {
                workspace.press_explorer_toggle(window, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|workspace, _: &ToggleGitPage, window, cx| {
                workspace.toggle_git_page(window, cx);
                cx.stop_propagation();
            }))
            .capture_action(
                cx.listener(|workspace, _: &ToggleMergeRequestsPage, window, cx| {
                    workspace.toggle_merge_requests_page(window, cx);
                    cx.stop_propagation();
                }),
            )
            .capture_action(
                cx.listener(|workspace, _: &ToggleCommandPalette, window, cx| {
                    workspace.toggle_command_palette(window, cx);
                    cx.stop_propagation();
                }),
            )
            .capture_action(cx.listener(|workspace, _: &SearchTabs, window, cx| {
                workspace.focus_search(window, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|workspace, _: &NextAttention, window, cx| {
                workspace.jump_to_attention(window, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|workspace, _: &GoBack, window, cx| {
                workspace.go_back(window, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|workspace, _: &GoForward, window, cx| {
                workspace.go_forward(window, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|workspace, _: &LastTab, window, cx| {
                workspace.last_tab(window, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|workspace, _: &SelectTab1, window, cx| {
                workspace.activate(0, window, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|workspace, _: &SelectTab2, window, cx| {
                workspace.activate(1, window, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|workspace, _: &SelectTab3, window, cx| {
                workspace.activate(2, window, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|workspace, _: &SelectTab4, window, cx| {
                workspace.activate(3, window, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|workspace, _: &SelectTab5, window, cx| {
                workspace.activate(4, window, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|workspace, _: &SelectTab6, window, cx| {
                workspace.activate(5, window, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|workspace, _: &SelectTab7, window, cx| {
                workspace.activate(6, window, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|workspace, _: &SelectTab8, window, cx| {
                workspace.activate(7, window, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|workspace, _: &SelectTab9, window, cx| {
                workspace.activate(8, window, cx);
                cx.stop_propagation();
            }))
            // Both halves of "any release": over this view, and outside it (an overlay, or
            // past the window's edge).
            .capture_any_mouse_up(cx.listener(|workspace, _, _, cx| {
                workspace.end_divider_drag(cx);
            }))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|workspace, _, _, cx| workspace.end_divider_drag(cx)),
            )
            .child(
                TitleBar::new()
                    .on_close_window(cx.listener(|workspace, _, window, cx| {
                        workspace.request_close_window(window, cx);
                    }))
                    .child(
                        // Occluding keeps the title bar's drag area from taking the
                        // buttons' clicks (Windows answers HTCAPTION over them).
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .occlude()
                            .child(self.sidebar_toggle(cx))
                            .when(file_panes.panes_enabled(), |buttons| {
                                buttons.child(self.explorer_toggle(cx))
                            })
                            .child(about::about_button())
                            .when(self.git.enabled(), |buttons| {
                                buttons.child(self.git_button(cx))
                            })
                            .when(self.merge_requests.enabled(), |buttons| {
                                buttons.child(self.merge_requests_button(cx))
                            })
                            .child(self.settings_button(cx)),
                    )
                    .children(self.perf_readout.as_ref().map(PerfReadoutHandle::view)),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .on_drag_move(cx.listener(
                        |workspace, event: &DragMoveEvent<ViewerDivider>, _, cx| {
                            workspace.drag_divider(event, cx);
                        },
                    ))
                    .on_drag_move(cx.listener(
                        |workspace, event: &DragMoveEvent<ExplorerDivider>, _, cx| {
                            workspace.drag_explorer_edge(event, cx);
                        },
                    ))
                    .children(sidebar)
                    .when(self.explorer_shown(), |content| {
                        content.child(self.explorer_panel(cx))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            // Settings and the empty state stay opaque.
                            .when(active.is_none(), |area| area.bg(cx.theme().background))
                            // Cached: sidebar frames (spinners, hover) reuse the terminal's
                            // last drawing. It draws again when it notifies, on a focus or
                            // window change (a refresh) and when its bounds change.
                            .children(
                                active.map(|view| {
                                    view.cached(StyleRefinement::default().size_full())
                                }),
                            )
                            .children(empty_state)
                            .when(self.settings.shows_page(), |area| {
                                area.track_focus(self.settings.focus()).child(
                                    settings_page::render(
                                        self.launchers.clone(),
                                        self.settings.start(),
                                        file_button,
                                        cx.listener(|workspace, _, window, cx| {
                                            workspace.open_settings_file(window, cx)
                                        }),
                                        cx,
                                    ),
                                )
                            })
                            .children(git_page)
                            // Cached: its list is not virtualized, so spinner frames and
                            // other tabs' changes reuse its last drawing.
                            .children(
                                merge_requests_page.map(|page| {
                                    page.cached(StyleRefinement::default().size_full())
                                }),
                            ),
                    )
                    .when_some(viewer, |content, viewer| {
                        content.child(self.viewer_divider(cx)).child(
                            div()
                                .flex_none()
                                .w(px(viewer_width - DIVIDER_WIDTH))
                                .h_full()
                                // Redrawn only when the viewer itself changes, not on each
                                // terminal frame.
                                .child(viewer.cached(StyleRefinement::default().size_full())),
                        )
                    })
                    .children(
                        self.palette
                            .as_ref()
                            .map(|open| command_palette::overlay(open.view())),
                    ),
            )
            .children(frame_probe)
    }
}

/// Covers an attention toast's text with a tooltip naming the key that goes to the next tab
/// needing attention, read from the keymap in use; nothing while no key runs it. The toast has
/// no tooltip of its own.
fn jump_key_tooltip(cx: &App) -> AnyElement {
    let Some(keys) = shortcuts::shortcut_text(NextAttention.name(), cx) else {
        return Empty.into_any_element();
    };
    // `shortcuts::with_shortcut`'s "label (keys)" format, without its unbound fallback.
    let tooltip: SharedString = format!("Go to the next tab needing attention ({keys})").into();
    div()
        .id("agent-notice-jump-key")
        .absolute()
        .inset_0()
        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
        .into_any_element()
}

#[cfg(test)]
mod tests;
