//! What the workspace knows about its tabs beyond the terminal itself: where each session
//! works, which git branch that folder is on, what the user set on each tab (name, color), and
//! how tabs are laid out (pinned, groups, order), which tabs a sidebar search matches and which
//! tab wants attention next, the window's title, how long a session has been in its status, and
//! where the window and its tabs were when it closed, which running instance owns that save,
//! which icon each new-tab launcher shows, the file explorer's tree, how the file viewer shows
//! a file (a Gherkin feature file as a page) and how wide it is, the links in terminal output
//! and documents, the shell commands run in the app (history), the shell integration marks
//! (OSC 133) in a shell's output, the emoji a variation selector widens in it, the progress
//! reports (OSC 9;4) in a program's output, how a running command is
//! labeled and badged, which tabs closing would interrupt, which clipboard writes wait for the
//! user, how far the mouse wheel scrolls, the performance readout's figures,
//! the About dialog's version line, how box-drawing and block characters are drawn, the
//! user's settings file and keyboard shortcuts, the
//! command palette's matching, the GitLab instance URL, and the window background's opacity and
//! blur. No UI dependency.

// Long test scenarios are exempt from the function length limit (docs/code-quality.md).
#![cfg_attr(test, allow(clippy::too_many_lines))]

mod about;
pub mod agents;
mod attention;
pub mod box_drawing;
mod clipboard_guard;
mod close_warning;
mod command_palette;
mod conversation;
mod diff_colors;
mod emoji_width;
mod exit_status;
mod file_pane_features;
pub mod file_tree;
pub mod file_view;
pub mod gherkin;
pub mod git;
pub mod gitlab;
mod history;
mod history_features;
mod history_shells;
mod in_place_agent;
mod instance_lock;
mod keymap;
mod lap;
mod last_command;
mod launcher_icon;
pub mod layout;
pub mod links;
mod location;
mod notification_features;
mod osc133;
pub mod pane_width;
mod paste_warning;
mod perf_stats;
mod platform;
mod progress;
mod remote_hosts;
mod running;
mod search;
mod settings;
mod start_error;
mod subagents;
mod tab;
mod tab_history;
mod tab_list;
mod tabs_state;
mod terminal_menu;
pub mod text_search;
mod time;
mod wheel;
mod window_background;
mod window_state;
mod workspace_features;

pub use about::version_line;
pub use agents::{
    ActivityPolicy, AgentDefinition, AgentId, AgentIdentity, AgentMode, ArgumentSetting,
    ArtifactFile, BellPrecedence, HOOK_PROGRAM_ENV, HookArtifactKind, HookArtifactPlan,
    HookNamePolicy, HookProtocol, HookSemantic, LaunchPlan, ModeReporting, NoStatusPolicy,
    Presentation, SessionKind, StatusPolicy, SubagentHooks, agents, apply_environment,
    is_spawn_tool, reads_unnamed_subagent_start,
};
pub use attention::{Attention, TitleSubject, next_attention, waiting_count, window_title};
pub use clipboard_guard::{
    CLIPBOARD_PREVIEW_CHARS, ClipboardAnswer, ClipboardGuard, ClipboardNotice, ClipboardOffer,
    ClipboardPolicy, ClipboardTarget, ClipboardWrites,
};
pub use close_warning::{
    AgentActivity, BusyReason, BusyTab, CloseTarget, CloseWarning, TabActivity, close_warning,
    switch_warning, unsaved_edits_warning,
};
pub use command_palette::{
    Candidate, FuzzyMatch, PaletteState, fuzzy_match, highlight_ranges, palette_lists, rank_matches,
};
pub use conversation::Conversation;
pub use diff_colors::{DiffColors, RgbaColor};
pub use emoji_width::EmojiWidener;
pub use exit_status::{contrast_ratio, exit_failed, exit_label};
pub use file_pane_features::{
    FileLinkAction, FilePaneFeatures, PaneChange, PaneEntry, pane_change,
};
pub use git::{
    ChangedFile, FileChange, GitHead, WorkingChanges, changed_files, ignored_names, lines_added,
    working_changes,
};
pub use history::{
    CommandHistory, HistoryEntry, HistoryMatches, HistoryScope, HistorySelection, append_entry,
    clear_history_file, entry_line, is_recordable, remove_command,
};
pub use history_features::{HistoryFeatures, HistoryKey};
pub use history_shells::{
    KnownShell, ShellChip, history_chips, shell_key, shell_name, switch_chip,
};
pub use in_place_agent::{
    InPlaceAgent, Leftover, RunEnd, RunEndOutcome, TabAtEnd, in_place_kind_label, shows_exit_toast,
};
pub use instance_lock::{held_by_other, lock_pid, lock_text};
pub use keymap::{
    HeldModifiers, KeybindingOverlay, Keymap, KeymapProblem, KeymapReason, Shortcut, action_label,
    is_terminal_input, short_name,
};
pub use lap::{Lap, format_lap, until_next_second};
pub use last_command::{LastCommand, saves_last_command};
pub use launcher_icon::{LauncherIcon, distro_icon, shell_icon};
pub use layout::{
    DropTarget, Group, GroupId, Item, Layout, SavedGroup, SavedItem, SavedLayout, TabId,
};
pub use location::{Location, display_path};
pub use notification_features::{NotificationFeatures, ToastKind, exit_toast_kind};
pub use osc133::{CommandLine, Osc133Scanner, PromptMark, new_mark_token};
pub use paste_warning::{PasteWarning, paste_warning};
pub use perf_stats::{
    CpuMeter, FrameSummary, FrameWindow, PERF_SAMPLE_INTERVAL, ProcessCounters, ProcessUsage,
    cpu_percent, filetime_duration, proc_stat_cpu_ticks, proc_statm_resident_pages, readout_text,
    ticks_duration,
};
pub use platform::Platform;
pub use progress::{ProgressScanner, ProgressState};
pub use remote_hosts::{
    DEFAULT_SERVER_PROGRAM, RemoteHost, RemoteHostField, RemoteHosts, host_part,
};
pub use running::{
    COMMAND_LABEL_CHARS, RUNNING_AFTER, RUNNING_PULSE_FOR, RunningBadge, command_label,
    format_clock, running_badge,
};
pub use search::{SearchedTab, TabQuery, step_match};
pub use settings::{
    DependentState, FeatureSwitch, FontSize, Settings, SettingsFile, SettingsLoad, TabCardField,
    TabCardFields, TerminalColors, UiTheme, installed_font_family, settings_backup_path,
};
pub use start_error::{StartError, folder_fallback};
pub use subagents::{Subagent, SubagentEvent, Subagents};
pub use tab::{TabColor, TabMeta};
pub use tab_history::TabHistory;
pub use tab_list::{ListMove, list_entry, list_step, listed_tabs};
pub use tabs_state::{SavedKind, SavedTab, TabsState};
pub use terminal_menu::{TerminalMenuEntry, TerminalMenuState, terminal_menu};
pub use wheel::{WheelScroll, notch_lines};
pub use window_background::{
    BLUR_NEEDS_OPACITY, BLUR_UNAVAILABLE, Backdrop, BlurControl, BlurSupport, MICA_FALLBACK,
    MICA_MIN_WINDOWS_BUILD, WindowBlur, WindowOpacity, WindowsSwitch, blur_options, shown_blur,
};
pub use window_state::{GridSize, Rect, WindowMode, WindowState};
pub use workspace_features::WorkspaceFeatures;
