//! The user's settings, kept in `settings.json` in the config folder. Every field is optional
//! with a default, a field with a value of the wrong type gets its default, and fields this
//! version doesn't know (from a newer version, or misspelled) are kept and written back. A
//! file that can't be read or isn't a JSON object is left on disk untouched: the defaults
//! apply, and the first save moves the broken file to `settings.json.bak` so the user's text
//! is never lost. Every change re-reads the file first, so edits made by hand or by another
//! instance since the start are kept.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::AgentId;
use crate::agents::CLAUDE;
use crate::clipboard_guard::ClipboardPolicy;
use crate::diff_colors::DiffColors;
use crate::file_tree::WslStart;
use crate::file_view::without_bom;
use crate::git::DiffHighlight;
use crate::gitlab::agent_prompt::PromptSlot;
use crate::gitlab::ignored_users::IgnoredUsers;
use crate::gitlab::merge_requests::{CheckInterval, MergeRequest, ReviewOrder};
use crate::gitlab::projects::Subscriptions;
use crate::gitlab::reminders::{ReminderDelays, ReminderHours};
use crate::gitlab::reviewers::NotifyScope;
use crate::keymap::KeybindingOverlay;
use crate::pane_width::{ExplorerWidth, GitListWidth, ViewerFraction};
use crate::remote_hosts::RemoteHosts;
use crate::window_background::{WindowBlur, WindowOpacity};
use crate::window_state::write_atomic;

/// The settings. A new field gets a default (through `Default`, as `#[serde(default)]` asks
/// for), so a file without it still loads, and `#[serde(deserialize_with = "lenient")]`, so a
/// value of the wrong type falls back to `T::default()` instead of breaking the whole file.
/// A field whose default isn't its type's `Default` needs a type that has it (a newtype).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The application UI theme.
    #[serde(deserialize_with = "lenient")]
    pub ui_theme: UiTheme,
    /// The terminal's colors: the UI theme's (the default) or a fixed scheme.
    #[serde(deserialize_with = "lenient")]
    pub terminal_colors: TerminalColors,
    /// The terminal's font family; empty (the default) for the built-in one. A family that
    /// isn't installed falls back to the built-in one too (the app checks).
    #[serde(deserialize_with = "lenient")]
    pub font_family: String,
    /// The terminal's font size.
    #[serde(deserialize_with = "lenient")]
    pub font_size: FontSize,
    /// The terminal background's opacity in percent (30-100); text stays opaque. See
    /// [`crate::Backdrop`].
    #[serde(deserialize_with = "lenient")]
    pub window_opacity: WindowOpacity,
    /// What shows through the translucent terminal background: as is, blurred or Mica.
    #[serde(deserialize_with = "lenient")]
    pub window_blur: WindowBlur,
    /// The shell the new-tab menu lists first and Ctrl+Shift+T opens, by its launcher id (`zsh`,
    /// `pwsh`, `powershell`, `git-bash`, `wsl:Ubuntu`; see the app's `Launcher::id`) or menu
    /// name (`Zsh`); empty (the default) for the automatic choice (`$SHELL`, Git Bash on
    /// Windows). A shell that isn't installed gets the automatic one too (the app checks).
    #[serde(deserialize_with = "lenient")]
    pub default_shell: String,
    /// The folder new WSL tabs start in (Windows only).
    #[serde(deserialize_with = "lenient")]
    pub wsl_start_folder: WslStart,
    /// Extra shell-style words for new Claude Code and Copilot CLI tabs.
    #[serde(deserialize_with = "lenient")]
    pub claude_args: String,
    #[serde(deserialize_with = "lenient")]
    pub copilot_args: String,
    /// Whether `claude` and `copilot` typed at a bash, zsh or PowerShell prompt run in place
    /// with the tab's status hooks (the shell integration defines functions for them). Off:
    /// they run unchanged. Read when a shell starts, so it applies to newly started shells.
    #[serde(deserialize_with = "lenient")]
    pub typed_agent_status: FeatureSwitch<true>,
    /// What happens when a program writes the clipboard (OSC 52): ask (the default), allow
    /// or deny, in every tab.
    #[serde(deserialize_with = "lenient")]
    pub clipboard_writes: ClipboardPolicy,
    #[serde(deserialize_with = "lenient")]
    pub tab_card: TabCardFields,
    /// Whether group headers show a hover card (basic and extended); the collapsed-group
    /// status stays either way. Independent of `tab_card`.
    #[serde(deserialize_with = "lenient")]
    pub group_hover_cards: FeatureSwitch<true>,
    /// Whether activity indicators animate (the Running badge's pulse, and later Copilot's
    /// working animation); off gives static indicators and no animation timers.
    #[serde(deserialize_with = "lenient")]
    pub activity_animations: FeatureSwitch<true>,
    /// The title bar's performance readout (frames per second, slowest frame, this app's CPU
    /// and memory). Off by default: it refreshes every second, even while idle.
    #[serde(deserialize_with = "lenient")]
    pub performance_readout: FeatureSwitch<false>,
    /// Master switch for Bowarp's command history: off stops collecting commands (memory and
    /// disk) and turns off the popup, inline suggestions and last-command capture and
    /// restoration. Stored data is kept. See [`crate::HistoryFeatures`].
    #[serde(deserialize_with = "lenient")]
    pub command_history: FeatureSwitch<true>,
    /// The HISTORY popup and its Up-key interception; needs `command_history`.
    #[serde(deserialize_with = "lenient")]
    pub history_popup: FeatureSwitch<true>,
    /// Ghost-text suggestions and their acceptance keys; needs `command_history`.
    #[serde(deserialize_with = "lenient")]
    pub inline_suggestions: FeatureSwitch<true>,
    /// Reopen the tabs saved at the last close. Off: start with a fresh tab and neither read
    /// nor write `tabs.json` (it is kept as it is). Read at start; saving stops at once.
    #[serde(deserialize_with = "lenient")]
    pub restore_tabs: FeatureSwitch<true>,
    /// Capture each tab's last shell command, save it with the tabs and offer it after a
    /// restart; needs `command_history` and `restore_tabs`. See [`crate::WorkspaceFeatures`].
    #[serde(deserialize_with = "lenient")]
    pub remember_last_command: FeatureSwitch<true>,
    /// Save the command each shell tab was still running when the window closed and run it
    /// again once the restored tab's shell shows its prompt; needs `restore_tabs`.
    #[serde(deserialize_with = "lenient")]
    pub restart_running_commands: FeatureSwitch<false>,
    /// The file explorer and file viewer panes and everything that scans, watches or loads
    /// files for them. Off hides both, closes the open files and sends file links to the
    /// system's handler; the pane widths below are kept. See [`crate::FilePaneFeatures`].
    #[serde(deserialize_with = "lenient")]
    pub file_panes: FeatureSwitch<true>,
    /// The Git page, its title-bar button and its key. Off closes the page (commit drafts
    /// stay in memory) and runs no `git` for it.
    #[serde(deserialize_with = "lenient")]
    pub git_page: FeatureSwitch<true>,
    /// The Merge Requests page, its title-bar button, its key and its sidebar row. Off closes
    /// the page; the GitLab connection settings stay usable.
    #[serde(deserialize_with = "lenient")]
    pub merge_requests_page: FeatureSwitch<true>,
    /// Git status outside the Git page: each tab's branch, the explorer's changed-file colors
    /// and git-ignored dimming, and the hover card's `+N`. Off reads no branch and runs no
    /// `git` for them (the folder shows instead); the Git page is unaffected.
    #[serde(deserialize_with = "lenient")]
    pub git_status: FeatureSwitch<true>,
    /// Toasts about agents (needs attention, ready for review, exited); status dots and
    /// badges stay either way. See [`crate::NotificationFeatures`].
    #[serde(deserialize_with = "lenient")]
    pub in_app_notifications: FeatureSwitch<true>,
    /// Merge request alerts and reminders also go to the system's notifications while the window
    /// is inactive, whatever the switch above says. Off by default: it shows titles outside the
    /// app and gives it a Windows app identity. See [`crate::NotificationFeatures`].
    #[serde(deserialize_with = "lenient")]
    pub system_merge_request_notifications: FeatureSwitch<false>,
    /// The file viewer's share of the window width, set by dragging its divider (not on the
    /// settings page).
    #[serde(deserialize_with = "lenient")]
    pub file_viewer_fraction: ViewerFraction,
    /// The file explorer's width in pixels (150-600), set by dragging its edge (not on the
    /// settings page).
    #[serde(deserialize_with = "lenient")]
    pub file_explorer_width: ExplorerWidth,
    /// The Git page's list of changes' width in pixels (170-680), set by dragging its edge
    /// (not on the settings page).
    #[serde(deserialize_with = "lenient")]
    pub git_list_width: GitListWidth,
    /// The machines remote tabs can run on (docs/remote.md), in menu order.
    #[serde(deserialize_with = "lenient")]
    pub remote_hosts: RemoteHosts,
    /// Changes to the default keyboard shortcuts, key by key (see [`crate::Keymap`]): an
    /// action name binds the key, `null` unbinds it. Kept as written, unusable entries too.
    #[serde(deserialize_with = "lenient")]
    pub keybindings: KeybindingOverlay,
    /// The Git page diff's colors; empty ones use their defaults.
    #[serde(deserialize_with = "lenient")]
    pub git_diff_colors: DiffColors,
    /// How finely the Git page diff highlights the changed text of a changed line.
    #[serde(deserialize_with = "lenient")]
    pub git_diff_highlight: DiffHighlight,
    /// The GitLab instance's URL, normalized (`crate::gitlab::normalize_instance_url`); empty
    /// (the default) when not set. Its token is in the OS credential store, never here.
    #[serde(deserialize_with = "lenient")]
    pub gitlab_url: String,
    /// The GitLab projects the Merge Requests page follows, per instance URL.
    #[serde(deserialize_with = "lenient")]
    pub gitlab_subscriptions: Subscriptions,
    /// Minutes between checks for open merge requests (1-60, 5 by default).
    #[serde(deserialize_with = "lenient")]
    pub gitlab_check_minutes: CheckInterval,
    /// "Ignore comments from": the usernames whose comments don't count, separated by commas, as
    /// typed ([`Settings::ignored_users`]); empty (the default): none.
    #[serde(deserialize_with = "lenient")]
    pub gitlab_ignore_comments_from: String,
    /// "Show reviewers": whether the Merge Requests page's rows say who the assigned reviewers
    /// are (Settings → Merge Requests, Reviewers; off by default).
    #[serde(deserialize_with = "lenient")]
    pub gitlab_show_reviewers: bool,
    /// "List merge requests I review first": To review's order ([`Settings::review_order`];
    /// Settings → Merge Requests, Reviewers; off by default).
    #[serde(deserialize_with = "lenient")]
    pub gitlab_my_reviews_first: bool,
    /// "Only notify me of merge requests I review": whose alert and remind
    /// ([`Settings::notify_scope`]; Settings → Merge Requests, Reviewers; off by default).
    #[serde(deserialize_with = "lenient")]
    pub gitlab_notify_my_reviews_only: bool,
    /// Reminders about stuck merge requests (Settings → Merge Requests, Reminders).
    #[serde(deserialize_with = "lenient")]
    pub gitlab_reminders: FeatureSwitch<true>,
    /// "Remind after": hours a reminder's reason lasts before the first reminder (1-168, 24).
    #[serde(deserialize_with = "lenient")]
    pub gitlab_remind_after_hours: ReminderHours,
    /// "Remind again every": hours between reminders while the reason holds (1-168, 24).
    #[serde(deserialize_with = "lenient")]
    pub gitlab_remind_again_hours: ReminderHours,
    /// The agent the merge request prompts run with, by its CLI selector (`claude`,
    /// `copilot`); empty or unknown: Claude Code ([`Settings::prompt_agent`]).
    #[serde(deserialize_with = "lenient")]
    pub gitlab_prompt_agent: String,
    /// Whether a run checks the merge request's branch out in its project's folder first
    /// (Settings → Merge Requests, Agent prompts; off by default: it changes a working tree).
    #[serde(deserialize_with = "lenient")]
    pub gitlab_checkout_branch: bool,
    /// Whether a run in a project's folder opens in a git worktree of its own for the merge request
    /// (Settings → Merge Requests, Agent prompts; off by default); used instead of
    /// `gitlab_checkout_branch`.
    #[serde(deserialize_with = "lenient")]
    pub gitlab_run_in_worktree: bool,
    /// The prompt for Mine's "N threads to address" ([`PromptSlot`]); empty: no action.
    #[serde(deserialize_with = "lenient")]
    pub gitlab_prompt_mine_threads: String,
    /// The prompt for Mine's "Conflicts" and "Rebase needed".
    #[serde(deserialize_with = "lenient")]
    pub gitlab_prompt_mine_conflicts: String,
    /// The prompt for Mine's "Pipeline failed".
    #[serde(deserialize_with = "lenient")]
    pub gitlab_prompt_mine_pipeline: String,
    /// The prompt for Mine's "Ready to merge".
    #[serde(deserialize_with = "lenient")]
    pub gitlab_prompt_mine_ready: String,
    /// The prompt for To review's "Waiting for review".
    #[serde(deserialize_with = "lenient")]
    pub gitlab_prompt_review_waiting: String,
    /// The prompt for To review's "To re-check".
    #[serde(deserialize_with = "lenient")]
    pub gitlab_prompt_review_recheck: String,
    /// The prompt for To review's "Reviewed by others".
    #[serde(deserialize_with = "lenient")]
    pub gitlab_prompt_review_others: String,
    /// Fields this version doesn't know, written back as they were.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiTheme {
    Light,
    #[default]
    Dark,
    Sepia,
}

impl UiTheme {
    /// The value as written in the settings file.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::Sepia => "sepia",
        }
    }

    /// The value written by [`UiTheme::as_str`]; anything else is `None`.
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Dark, Self::Light, Self::Sepia]
            .into_iter()
            .find(|theme| theme.as_str() == name)
    }
}

/// The terminal's color scheme: the UI theme's, or one of the themes' schemes whatever the UI.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalColors {
    #[default]
    MatchTheme,
    Dark,
    Light,
    Sepia,
}

impl TerminalColors {
    /// The value as written in the settings file.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MatchTheme => "match_theme",
            Self::Dark => "dark",
            Self::Light => "light",
            Self::Sepia => "sepia",
        }
    }

    /// The value written by [`TerminalColors::as_str`]; anything else is `None`.
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::MatchTheme, Self::Dark, Self::Light, Self::Sepia]
            .into_iter()
            .find(|colors| colors.as_str() == name)
    }

    /// The theme whose terminal colors apply while the UI uses `ui_theme`.
    pub fn scheme(self, ui_theme: UiTheme) -> UiTheme {
        match self {
            Self::MatchTheme => ui_theme,
            Self::Dark => UiTheme::Dark,
            Self::Light => UiTheme::Light,
            Self::Sepia => UiTheme::Sepia,
        }
    }
}

/// Optional pieces of a sidebar tab hover card. The name and shortcut are unconditional.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabCardField {
    Status,
    Location,
    Changes,
    /// The changed files under the `+N` line; needs [`TabCardField::Changes`] too.
    ChangedFiles,
    ProgramTitle,
    SessionKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TabCardFields {
    #[serde(deserialize_with = "lenient_enabled")]
    pub enabled: bool,
    #[serde(deserialize_with = "lenient_enabled")]
    pub status: bool,
    #[serde(deserialize_with = "lenient_enabled")]
    pub location: bool,
    #[serde(deserialize_with = "lenient_enabled")]
    pub changes: bool,
    /// Off initially (a missing or non-boolean value reads as off).
    #[serde(deserialize_with = "lenient")]
    pub changed_files: bool,
    #[serde(deserialize_with = "lenient_enabled")]
    pub program_title: bool,
    #[serde(deserialize_with = "lenient_enabled")]
    pub session_kind: bool,
}

impl Default for TabCardFields {
    fn default() -> Self {
        Self {
            enabled: true,
            status: true,
            location: true,
            changes: true,
            changed_files: false,
            program_title: true,
            session_kind: true,
        }
    }
}

impl TabCardFields {
    /// Whether the card shows at all. `changed_files` doesn't count: it is part of `changes`.
    pub fn active(self) -> bool {
        self.enabled
            && (self.status
                || self.location
                || self.changes
                || self.program_title
                || self.session_kind)
    }

    pub fn keeps(self, field: TabCardField) -> bool {
        self.active()
            && match field {
                TabCardField::Status => self.status,
                TabCardField::Location => self.location,
                TabCardField::Changes => self.changes,
                TabCardField::ChangedFiles => self.changes && self.changed_files,
                TabCardField::ProgramTitle => self.program_title,
                TabCardField::SessionKind => self.session_kind,
            }
    }

    /// The fields as shown: without the "Git status in tabs and explorer" switch
    /// (`git_status` false) there is no `+N` nor changed files; their values are kept in
    /// the settings.
    pub fn with_git_status(self, git_status: bool) -> Self {
        Self {
            changes: self.changes && git_status,
            changed_files: self.changed_files && git_status,
            ..self
        }
    }

    /// Do not even compute a piece that is unchecked or whose card is disabled.
    pub fn keep<T>(self, field: TabCardField, value: impl FnOnce() -> T) -> Option<T> {
        self.keeps(field).then(value)
    }
}

fn lenient_enabled<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    Ok(Value::deserialize(deserializer)?.as_bool().unwrap_or(true))
}

impl Settings {
    /// The font family the user set, trimmed; `None` for the built-in one.
    pub fn font_family(&self) -> Option<&str> {
        Some(self.font_family.trim()).filter(|family| !family.is_empty())
    }

    /// The default shell the user set, trimmed; `None` for the automatic one.
    pub fn default_shell(&self) -> Option<&str> {
        Some(self.default_shell.trim()).filter(|shell| !shell.is_empty())
    }

    pub fn agent_arguments(&self, agent: AgentId) -> &str {
        let key = agent.argument_setting().key;
        match key {
            "claude_args" => &self.claude_args,
            "copilot_args" => &self.copilot_args,
            _ => self.extra.get(key).and_then(Value::as_str).unwrap_or(""),
        }
    }

    pub fn set_agent_arguments(&mut self, agent: AgentId, value: String) {
        let key = agent.argument_setting().key;
        match key {
            "claude_args" => self.claude_args = value,
            "copilot_args" => self.copilot_args = value,
            _ => {
                self.extra.insert(key.into(), Value::String(value));
            }
        }
    }

    /// The order of the Merge Requests page's To review.
    pub fn review_order(&self) -> ReviewOrder {
        if self.gitlab_my_reviews_first {
            return ReviewOrder::MyReviewsFirst;
        }
        ReviewOrder::ByState
    }

    /// The users whose comments on merge requests don't count.
    pub fn ignored_users(&self) -> IgnoredUsers {
        IgnoredUsers::parse(&self.gitlab_ignore_comments_from)
    }

    /// Whose merge requests alert and remind the user.
    pub fn notify_scope(&self) -> NotifyScope {
        if self.gitlab_notify_my_reviews_only {
            return NotifyScope::MyReviews;
        }
        NotifyScope::Subscribed
    }

    /// The reminder delays; none while reminders or the Merge Requests page are off.
    pub fn reminder_delays(&self) -> Option<ReminderDelays> {
        let on = self.gitlab_reminders.is_on() && self.merge_requests_page.is_on();
        on.then_some(ReminderDelays {
            after: self.gitlab_remind_after_hours,
            again: self.gitlab_remind_again_hours,
        })
    }

    /// The agent the merge request prompts run with: Claude Code unless another is set.
    pub fn prompt_agent(&self) -> AgentId {
        AgentId::from_cli_selector(self.gitlab_prompt_agent.trim()).unwrap_or(CLAUDE)
    }

    /// The prompt set for `slot`, trimmed; none when empty (no action).
    pub fn agent_prompt(&self, slot: PromptSlot) -> Option<&str> {
        let prompt = match slot {
            PromptSlot::MineThreads => &self.gitlab_prompt_mine_threads,
            PromptSlot::MineConflicts => &self.gitlab_prompt_mine_conflicts,
            PromptSlot::MinePipeline => &self.gitlab_prompt_mine_pipeline,
            PromptSlot::MineReady => &self.gitlab_prompt_mine_ready,
            PromptSlot::ReviewWaiting => &self.gitlab_prompt_review_waiting,
            PromptSlot::ReviewRecheck => &self.gitlab_prompt_review_recheck,
            PromptSlot::ReviewOthers => &self.gitlab_prompt_review_others,
        };
        Some(prompt.trim()).filter(|prompt| !prompt.is_empty())
    }

    /// The prompts set for `request` as listed in Mine (`mine`) or To review, in the slots' order;
    /// the same prompt set for several slots comes once, at its first place.
    pub fn agent_prompts(&self, mine: bool, request: &MergeRequest) -> Vec<&str> {
        let mut prompts = Vec::new();
        for prompt in PromptSlot::of(mine, request).filter_map(|slot| self.agent_prompt(slot)) {
            if !prompts.contains(&prompt) {
                prompts.push(prompt);
            }
        }
        prompts
    }

    pub fn set_agent_prompt(&mut self, slot: PromptSlot, value: String) {
        let prompt = match slot {
            PromptSlot::MineThreads => &mut self.gitlab_prompt_mine_threads,
            PromptSlot::MineConflicts => &mut self.gitlab_prompt_mine_conflicts,
            PromptSlot::MinePipeline => &mut self.gitlab_prompt_mine_pipeline,
            PromptSlot::MineReady => &mut self.gitlab_prompt_mine_ready,
            PromptSlot::ReviewWaiting => &mut self.gitlab_prompt_review_waiting,
            PromptSlot::ReviewRecheck => &mut self.gitlab_prompt_review_recheck,
            PromptSlot::ReviewOthers => &mut self.gitlab_prompt_review_others,
        };
        *prompt = value;
    }

    pub fn from_json(text: &str) -> serde_json::Result<Self> {
        serde_json::from_str(without_bom(text))
    }

    /// Pretty JSON. Fails only for a value JSON can't hold (a non-UTF-8 path).
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }
}

/// A persisted on/off switch whose default is `DEFAULT`: a missing value, or one that isn't a
/// JSON boolean, reads as `DEFAULT` (through `lenient`, since `Default` gives it) and is
/// written back as a plain boolean. The pattern for every feature switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FeatureSwitch<const DEFAULT: bool>(bool);

impl<const DEFAULT: bool> FeatureSwitch<DEFAULT> {
    pub fn new(on: bool) -> Self {
        Self(on)
    }

    pub fn is_on(self) -> bool {
        self.0
    }
}

impl<const DEFAULT: bool> Default for FeatureSwitch<DEFAULT> {
    fn default() -> Self {
        Self(DEFAULT)
    }
}

/// How a switch that needs a parent option looks: it keeps its value but can't be changed
/// while the parent is off, and says which option it needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependentState {
    pub enabled: bool,
    /// Shown beside the disabled control; `None` while enabled.
    pub caption: Option<String>,
}

impl DependentState {
    pub fn new(parent_on: bool, parent_name: &str) -> Self {
        Self::requiring(&[(parent_name, parent_on)])
    }

    /// A switch that needs every parent: disabled while any is off, the caption names the
    /// first one that is.
    pub fn requiring(parents: &[(&str, bool)]) -> Self {
        let unmet = parents.iter().find(|(_, on)| !on);
        Self {
            enabled: unmet.is_none(),
            caption: unmet.map(|(name, _)| format!("Needs \"{name}\" to be on.")),
        }
    }
}

/// The terminal's font size in points, kept within [`FontSize::MIN`]..=[`FontSize::MAX`]: a
/// value outside is clamped when read, a value of the wrong type gives [`FontSize::DEFAULT`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(transparent)]
pub struct FontSize(f32);

impl FontSize {
    pub const MIN: f32 = 6.0;
    pub const MAX: f32 = 72.0;
    pub const DEFAULT: f32 = 14.0;

    /// `points` clamped to the range; not a number gives the default.
    pub fn new(points: f32) -> Self {
        if points.is_nan() {
            return Self::default();
        }
        Self(points.clamp(Self::MIN, Self::MAX))
    }

    pub fn points(self) -> f32 {
        self.0
    }
}

impl Default for FontSize {
    fn default() -> Self {
        Self(Self::DEFAULT)
    }
}

impl<'de> Deserialize<'de> for FontSize {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        f32::deserialize(deserializer).map(Self::new)
    }
}

/// `deserialize_with` for every `Settings` field: a value of the wrong type (or `null`) gives
/// `T::default()` and is dropped at the next save. Fails only on invalid JSON.
pub(crate) fn lenient<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned + Default,
{
    let value = Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

/// What reading the settings file found.
#[derive(Debug, PartialEq)]
pub enum SettingsLoad {
    /// No file yet: the defaults apply.
    Missing,
    /// Boxed: `Settings` grows with every setting.
    Loaded(Box<Settings>),
    /// The file can't be read or isn't valid settings; the error says why.
    Broken(String),
}

impl SettingsLoad {
    pub fn read(path: &Path) -> Self {
        match fs::read_to_string(path) {
            Ok(text) => match Settings::from_json(&text) {
                Ok(settings) => Self::Loaded(Box::new(settings)),
                Err(err) => Self::Broken(err.to_string()),
            },
            Err(err) if err.kind() == io::ErrorKind::NotFound => Self::Missing,
            Err(err) => Self::Broken(err.to_string()),
        }
    }
}

/// Where a broken settings file is moved before the first save replaces it.
pub fn settings_backup_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".bak");
    path.with_file_name(name)
}

/// The settings and the file they are saved to. Without a file (no config folder) they live
/// only in memory and saving does nothing.
#[derive(Debug, Default)]
pub struct SettingsFile {
    settings: Settings,
    path: Option<PathBuf>,
    /// Why the file read last is broken, until a save moves it aside.
    load_error: Option<String>,
    /// Why the last save failed, until one succeeds.
    save_error: Option<String>,
    /// Whether `set_unsaved` changed the settings, or a save failed, since they were last
    /// read or saved.
    unsaved: bool,
}

impl SettingsFile {
    /// The settings saved at `path`, else the defaults. A broken file is left as it is, with
    /// the reason in `load_error`.
    pub fn load(path: PathBuf) -> Self {
        let mut file = Self {
            path: Some(path),
            ..Self::default()
        };
        file.reload();
        file
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Why the file is ignored (broken: the defaults or the last good settings apply), until a
    /// save moves it to `settings_backup_path`.
    pub fn load_error(&self) -> Option<&str> {
        self.load_error.as_deref()
    }

    /// Why the last save failed (the change still applies in memory), until a save succeeds.
    pub fn save_error(&self) -> Option<&str> {
        self.save_error.as_deref()
    }

    /// Take the settings from the file again: a good file replaces them (and any change made
    /// with `set_unsaved`), a missing or broken one keeps them (a broken one sets
    /// `load_error`). For a file edited by hand while the app runs. After a failed save the
    /// settings are kept too, so the change that couldn't be saved still applies; the next
    /// `update` saves it again.
    pub fn reload(&mut self) {
        let Some(path) = &self.path else {
            return;
        };
        match SettingsLoad::read(path) {
            SettingsLoad::Missing => self.load_error = None,
            SettingsLoad::Loaded(_) if self.save_error.is_some() => self.load_error = None,
            SettingsLoad::Loaded(settings) => {
                self.settings = *settings;
                self.load_error = None;
                self.unsaved = false;
            }
            SettingsLoad::Broken(error) => self.load_error = Some(error),
        }
    }

    /// Re-read the file (keeping changes made on disk since), apply `change` and save when it
    /// changed anything or a `set_unsaved` preview is still unsaved; `Ok(true)` when it saved.
    /// The re-read alone may change the settings
    /// too, so `Ok(false)` doesn't mean they are as before. On a failed save the change is
    /// kept in memory and the error in `save_error`.
    ///
    /// Every call that changes something writes the file: for a value dragged or stepped
    /// continuously (slider, pane width), call it once when the gesture ends, not per frame.
    pub fn update(&mut self, change: impl FnOnce(&mut Settings)) -> io::Result<bool> {
        self.reload();
        self.change_and_save(change)
    }

    /// Like `update`, but while the file is broken the change applies in memory only
    /// (`Ok(false)`, not marked unsaved: a later `update` that changes nothing still leaves the
    /// broken file alone) and the file is left as it is. For layout changes (a pane
    /// resized): the user isn't looking at the settings then, so the broken file they may be
    /// fixing in an editor mustn't be moved to `settings_backup_path` under them. The change
    /// lasts until the file is read again; the next save of a still broken file keeps it.
    pub fn update_unless_broken(&mut self, change: impl FnOnce(&mut Settings)) -> io::Result<bool> {
        self.reload();
        if self.load_error.is_some() {
            change(&mut self.settings);
            return Ok(false);
        }
        self.change_and_save(change)
    }

    fn change_and_save(&mut self, change: impl FnOnce(&mut Settings)) -> io::Result<bool> {
        let before = self.settings.clone();
        change(&mut self.settings);
        // Without a good file to re-read (missing or broken), a previewed value is already in
        // memory: still save it.
        if self.settings == before && !self.unsaved {
            return Ok(false);
        }
        self.save()?;
        Ok(true)
    }

    /// Change the settings in memory only, without reading or writing the file: a value
    /// previewed while a gesture lasts (a slider being dragged). The `update` that ends the
    /// gesture re-reads the file and saves the final value, even when it equals the preview; a
    /// `reload` of a good file drops the unsaved change, a missing or broken file keeps it.
    pub fn set_unsaved(&mut self, change: impl FnOnce(&mut Settings)) {
        change(&mut self.settings);
        self.unsaved = true;
    }

    /// Save the settings when there is no file yet, so that it can be opened (in the file
    /// viewer); an existing file, broken or not, is left as it is. `Ok(true)` when it saved.
    pub fn create_if_missing(&mut self) -> io::Result<bool> {
        let Some(path) = &self.path else {
            return Ok(false);
        };
        if SettingsLoad::read(path) != SettingsLoad::Missing {
            return Ok(false);
        }
        self.save()?;
        Ok(true)
    }

    /// Write the settings to the file (see `write_atomic`), first moving it to
    /// `settings_backup_path` (replacing an older backup) if it is broken now. Overwrites
    /// changes made on disk since the last read: `update` re-reads first.
    pub fn save(&mut self) -> io::Result<()> {
        let result = self.write();
        self.save_error = result.as_ref().err().map(ToString::to_string);
        self.unsaved = result.is_err();
        result
    }

    fn write(&mut self) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let text = self.settings.to_json().map_err(io::Error::other)?;
        // Checked again: another instance or the user may have fixed or broken it since.
        if let SettingsLoad::Broken(_) = SettingsLoad::read(path) {
            match fs::rename(path, settings_backup_path(path)) {
                Ok(()) => {}
                // Removed or moved meanwhile: nothing to keep.
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => return Err(err),
            }
        }
        self.load_error = None;
        write_atomic(path, &text)
    }
}

/// The installed family to draw `requested` in: its name as listed in `installed` (the
/// platform's family names), or `None` when it isn't listed. Windows matches names ignoring
/// case. Names starting with `.` (GPUI's aliases, like `.SystemUIFont`) are
/// refused: they stand for proportional fonts.
pub fn installed_font_family<'a>(
    installed: &'a [String],
    requested: &str,
    platform: crate::Platform,
) -> Option<&'a str> {
    if requested.is_empty() || requested.starts_with('.') {
        return None;
    }
    if platform == crate::Platform::Windows {
        let requested_lower = requested.to_lowercase();
        return installed
            .iter()
            .find(|name| name.to_lowercase() == requested_lower)
            .map(String::as_str);
    }
    installed
        .iter()
        .find(|name| name.as_str() == requested)
        .map(String::as_str)
}

#[cfg(test)]
mod tests;
