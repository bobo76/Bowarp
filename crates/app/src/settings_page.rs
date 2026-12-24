//! The settings page, shown in the terminal area while the sidebar's Settings row is
//! selected: built on gpui-component's `setting` module (a search over the rows' titles,
//! descriptions and keywords, pages on the left, groups of rows on the right), with a banner
//! for the settings file's load or save error and an "Open settings file" button.
//!
//! A row bound to a field of `Settings` ([`bound_row`], [`switch_row`], [`text_row`],
//! [`slider_row`], [`dropdown_row`], [`color_row`]) applies a change live and saves it once
//! per gesture, and offers "Reset to default" while the value differs from the default. Rows
//! go into the page functions below ([`appearance_groups`], [`terminal_groups`]); the Keyboard
//! page is in `keyboard`, the Merge Requests page in `merge_requests`, the Remote hosts page in
//! `remote_hosts`.

use std::rc::Rc;
use std::sync::LazyLock;

use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::color_picker::{ColorPickerEvent, ColorPickerState, ColorSelect};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::link::Link;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::setting::{
    SelectIndex, SettingField, SettingGroup, SettingItem, SettingPage, Settings as SettingsView,
};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IconName, Side, Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Anchor, AnyElement, App, AppContext, Axis, ClickEvent, ClipboardItem, Div, Entity, Focusable,
    InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, Subscription, Window, div, px,
};
use workspace_model::file_tree::WslStart;
use workspace_model::git::DiffHighlight;
use workspace_model::{
    BlurControl, ClipboardPolicy, DependentState, DiffColors, FeatureSwitch, FontSize, RgbaColor,
    Settings, TabCardField, TerminalColors, UiTheme, WindowBlur, WindowOpacity, blur_options,
    shown_blur,
};

use crate::about;
use crate::assets::CODE_ICON;
use crate::color::{from_hsla, to_hsla};
use crate::history;
use crate::keymap;
use crate::launcher::{self, Launcher};
use crate::settings_file;
use crate::sidebar;
use crate::terminal_element::DEFAULT_FONT_FAMILY;
use crate::window_background;

mod keyboard;
mod merge_requests;
mod remote_hosts;

#[cfg(test)]
mod tests;

pub use keyboard::{KeyRecorder, init as init_keyboard};

/// The settings' page shown when they open (they weren't drawn in the last frame); once shown,
/// the page the user picked stays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsStart {
    #[default]
    First,
    /// "Open GitLab settings" on the Merge Requests page.
    MergeRequests,
}

const MERGE_REQUESTS_PAGE: &str = "Merge Requests";

/// What the page's "Open settings file" button can do right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsFileButton {
    Opens,
    /// The file would open in the file viewer, and no tab is open to hold it.
    NeedsTab,
}

/// The settings page: the error banners, the pages, and the "Open settings file" button, which
/// is disabled for [`SettingsFileButton::NeedsTab`].
pub fn render(
    launchers: Rc<[Launcher]>,
    start: SettingsStart,
    file_button: SettingsFileButton,
    on_open_file: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    let needs_tab = file_button == SettingsFileButton::NeedsTab;
    div()
        .debug_selector(|| "settings-background".into())
        .size_full()
        .flex()
        .flex_col()
        .bg(theme.background)
        .children(file_banners(cx))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .child(settings_view(launchers, start, cx)),
        )
        .child(
            div()
                .flex_none()
                .p_2()
                .border_t_1()
                .border_color(theme.border)
                .child(
                    // A disabled button shows no tooltip of its own: the box around it does.
                    div()
                        .id("open-settings-file-box")
                        .w(px(234.))
                        .when(needs_tab, |button_box| {
                            button_box.tooltip(|window, cx| {
                                Tooltip::new("Open a tab to view the file").build(window, cx)
                            })
                        })
                        .child(
                            Button::new("open-settings-file")
                                .icon(Icon::empty().path(CODE_ICON))
                                .label("Open settings file")
                                .outline()
                                .small()
                                .w_full()
                                .disabled(needs_tab)
                                .when(!needs_tab, |button| {
                                    button.tooltip(
                                        "Show settings.json in the file viewer (or the system's \
                                         app)",
                                    )
                                })
                                .on_click(on_open_file),
                        ),
                ),
        )
}

/// The Appearance page: UI theme, terminal font, window background and hover cards.
fn appearance_groups() -> Vec<SettingGroup> {
    vec![
        SettingGroup::new()
            .title("Theme")
            .item(ui_theme_row().keywords(["appearance", "dark", "light", "sepia", "colors"]))
            .item(terminal_colors_row().keywords(["appearance", "terminal", "colors", "scheme"])),
        SettingGroup::new().title("Font").items([
            text_row(
                "Font family",
                format!(
                    "The terminal's font, as installed. Empty, or a font that isn't installed, \
                     uses {DEFAULT_FONT_FAMILY}."
                ),
                DEFAULT_FONT_FAMILY,
                SettingsField::new(
                    |settings| settings.font_family.clone(),
                    |settings, family| settings.font_family = family.trim().to_owned(),
                ),
            )
            .keywords(["typeface", "monospace", "text"]),
            slider_row(
                "Font size",
                "The terminal's font size, in points.",
                FONT_SIZE_SLIDER,
                SettingsField::new(
                    |settings| settings.font_size.points(),
                    |settings, size| settings.font_size = FontSize::new(size),
                ),
            )
            .keywords(["text", "zoom", "points"]),
        ]),
        window_group(),
        tab_card_group(),
        SettingGroup::new().title("Group hover card").item(
            switch_row(
                "Group hover cards",
                "Show a card beside a hovered group header. Off: no group cards; a collapsed \
                 group still shows its status. Independent of the tab hover card.",
                SettingsField::new(
                    |settings| settings.group_hover_cards.is_on(),
                    |settings, value| settings.group_hover_cards = FeatureSwitch::new(value),
                ),
            )
            .keywords(["group", "hover", "card", "sidebar"]),
        ),
        SettingGroup::new().title("Animation").item(
            switch_row(
                "Activity animations",
                "Animate the sidebar's activity indicators (the Running badge's pulse, the \
                 working spinner). Off: static indicators and no animation \
                 timers; status still updates.",
                SettingsField::new(
                    |settings| settings.activity_animations.is_on(),
                    |settings, value| settings.activity_animations = FeatureSwitch::new(value),
                ),
            )
            .keywords(["motion", "pulse", "working", "spinner", "sidebar"]),
        ),
    ]
}

/// The Git page: its switch, git status, the diff's highlight and colors.
fn git_groups() -> Vec<SettingGroup> {
    vec![
        SettingGroup::new()
            .title("Git")
            .item(
                switch_row(
                    "Git page",
                    "Show the Git page (Ctrl+Shift+G, the title bar button) to stage, unstage \
                     and commit in the selected tab's repository. Off: the button is hidden and \
                     the shortcut does nothing, the page and its sidebar row close, no new \
                     git command runs for it, and commit messages being written are kept while \
                     the app runs.",
                    SettingsField::new(
                        |settings| settings.git_page.is_on(),
                        |settings, value| settings.git_page = FeatureSwitch::new(value),
                    ),
                )
                .keywords([
                    "git",
                    "commit",
                    "stage",
                    "diff",
                    "repository",
                    "changes",
                ]),
            )
            .item(
                switch_row(
                    GIT_STATUS_TITLE,
                    "Show each tab's branch, the explorer's changed-file colors and git-ignored \
                 dimming, and the hover card's +N. Off: the tab shows its folder instead and \
                     no git runs for them; the Git page is unaffected.",
                    SettingsField::new(
                        |settings| settings.git_status.is_on(),
                        |settings, value| settings.git_status = FeatureSwitch::new(value),
                    ),
                )
                .keywords(["git", "branch", "explorer", "ignored", "changes", "status"]),
            )
            .item(git_diff_highlight_row()),
        diff_colors_group(),
    ]
}

/// The Git page diff's colors.
fn diff_colors_group() -> SettingGroup {
    SettingGroup::new().title("Diff colors").items([
        color_row(
            "Diff background",
            "The background of the Git page's diff. Empty: the theme's background.",
            None,
            SettingsField::new(
                |settings| settings.git_diff_colors.background.clone(),
                |settings, color| settings.git_diff_colors.background = color,
            ),
        )
        .keywords(["git", "diff", "color", "background"]),
        color_row(
            "Diff text",
            "The color of the diff's lines. Empty: the theme's text color.",
            None,
            SettingsField::new(
                |settings| settings.git_diff_colors.text.clone(),
                |settings, color| settings.git_diff_colors.text = color,
            ),
        )
        .keywords(["git", "diff", "color", "font", "foreground"]),
        color_row(
            "Added",
            "The background of the changed words (or characters) of an added line; the whole \
             line gets it dimmed. A selected line shows it lighter.",
            Some(DiffColors::DEFAULT_ADDED),
            SettingsField::new(
                |settings| settings.git_diff_colors.added.clone(),
                |settings, color| settings.git_diff_colors.added = color,
            ),
        )
        .keywords([
            "git",
            "diff",
            "color",
            "green",
            "insertion",
            "word",
            "highlight",
        ]),
        color_row(
            "Removed",
            "The background of the changed words (or characters) of a removed line; the whole \
             line gets it dimmed. A selected line shows it lighter.",
            Some(DiffColors::DEFAULT_REMOVED),
            SettingsField::new(
                |settings| settings.git_diff_colors.removed.clone(),
                |settings, color| settings.git_diff_colors.removed = color,
            ),
        )
        .keywords([
            "git",
            "diff",
            "color",
            "red",
            "deletion",
            "word",
            "highlight",
        ]),
    ])
}

/// The `git_diff_highlight` setting: how finely a changed line's changed text is highlighted.
fn git_diff_highlight_row() -> SettingItem {
    let options = [
        (DiffHighlight::Words, "Words"),
        (DiffHighlight::Characters, "Characters"),
    ]
    .map(|(highlight, label)| DropdownOption::new(highlight.as_str(), label));
    dropdown_row(
        "Diff highlight",
        "What the Git page's diff highlights in a changed line that resembles the removed (or \
         added) line beside it: the words that differ, or the characters. Unlike lines get no \
         highlight.",
        DropdownChoices::new(options, |value| format!("{value} (unknown)").into()),
        SettingsField::new(
            |settings| settings.git_diff_highlight.as_str().to_owned(),
            |settings, value| {
                settings.git_diff_highlight = DiffHighlight::from_name(&value).unwrap_or_default();
            },
        ),
    )
    .keywords(["git", "diff", "word", "character", "highlight", "changed"])
}

/// The "Git status in tabs and explorer" switch, named too by the hover card rows needing it.
const GIT_STATUS_TITLE: &str = "Git status in tabs and explorer";

/// The font size slider's range and step; the file accepts `FontSize::MIN..=MAX`.
const FONT_SIZE_SLIDER: SliderRange = SliderRange {
    min: 8.,
    max: 32.,
    step: 1.,
    unit: "",
};

/// The opacity slider, in percent; the file accepts the same range.
const OPACITY_SLIDER: SliderRange = SliderRange {
    min: WindowOpacity::MIN as f32,
    max: WindowOpacity::MAX as f32,
    step: 5.,
    unit: "%",
};

/// The window background: panel opacity and what shows through it.
fn window_group() -> SettingGroup {
    SettingGroup::new().title("Window").items([
        slider_row(
            "Opacity",
            "Below 100 % the desktop shows through the terminal's default background, sidebar \
             and file explorer. Text, colored terminal cells, the file viewer, Settings, title \
             bar and overlays stay opaque.",
            OPACITY_SLIDER,
            SettingsField::new(
                |settings| f32::from(settings.window_opacity.percent()),
                |settings, percent| {
                    settings.window_opacity = WindowOpacity::new(f64::from(percent));
                },
            ),
        )
        .keywords([
            "window",
            "transparency",
            "transparent",
            "translucent",
            "see-through",
            "alpha",
        ]),
        blur_row(),
    ])
}

/// The `window_blur` setting, with this system's choices (Acrylic and Mica on Windows), disabled
/// where it can't apply (see `BlurControl`).
fn blur_row() -> SettingItem {
    let windows = cfg!(windows);
    let options: Vec<_> = blur_options(windows)
        .iter()
        .map(|(blur, label)| DropdownOption::new(blur.as_str(), *label))
        .collect();
    let description = if windows {
        "What shows through the terminal's translucent background: the desktop as it is, \
         blurred (Acrylic), or Windows 11's Mica material."
    } else {
        "What shows through the terminal's translucent background: the desktop as it is, or \
         blurred. Blur works on KDE Plasma (Wayland)."
    };
    dropdown_row(
        "Background blur",
        description,
        DropdownChoices::new(options, |value| format!("{value} (unknown)").into()).state(|cx| {
            let settings = settings_file::settings(cx);
            let control = BlurControl::new(
                settings.window_opacity,
                settings.window_blur,
                window_background::blur_support(cx),
            );
            ControlState {
                enabled: control.enabled,
                caption: control.caption.map(SharedString::from),
            }
        }),
        SettingsField::new(
            move |settings| {
                shown_blur(windows, settings.window_blur)
                    .as_str()
                    .to_owned()
            },
            |settings, value| {
                settings.window_blur = WindowBlur::from_name(&value).unwrap_or_default();
            },
        ),
    )
    .keywords([
        "window",
        "acrylic",
        "mica",
        "frosted",
        "glass",
        "transparency",
        "backdrop",
    ])
}

/// The Terminal page's groups. Later steps add their rows (launcher paths and icons) here.
fn terminal_groups(launchers: Rc<[Launcher]>) -> Vec<SettingGroup> {
    let mut shell = SettingGroup::new()
        .title("Shell")
        .item(default_shell_row(launchers.clone()));
    // WSL distros are offered on Windows only.
    if cfg!(windows) {
        shell = shell.item(wsl_start_row());
    }
    vec![
        shell,
        command_history_group(),
        agent_arguments_group(&launchers),
        typed_agents_group(),
        SettingGroup::new()
            .title("Clipboard")
            .item(clipboard_writes_row()),
    ]
}

/// The `wsl_start_folder` setting: where new WSL tabs start.
fn wsl_start_row() -> SettingItem {
    let options = [
        (
            WslStart::HomeUnlessInDistro,
            "Home, unless the folder is in the distro",
        ),
        (WslStart::Home, "Home"),
        (WslStart::CurrentFolder, "Current folder"),
    ]
    .map(|(start, label)| DropdownOption::new(start.as_str(), label));
    dropdown_row(
        "WSL tabs start in",
        "The folder a new WSL tab opens in: the Linux home folder, or the tab's folder (a \
         Windows folder opens as its /mnt path). By default a folder inside the distro is kept. \
         Tabs already open keep theirs.",
        DropdownChoices::new(options, |value| format!("{value} (unknown)").into()),
        SettingsField::new(
            |settings| settings.wsl_start_folder.as_str().to_owned(),
            |settings, value| {
                settings.wsl_start_folder = WslStart::from_name(&value).unwrap_or_default();
            },
        ),
    )
    .keywords([
        "wsl",
        "linux",
        "home",
        "folder",
        "directory",
        "distro",
        "cd",
    ])
}

/// The `typed_agent_status` switch: `claude` and `copilot` typed at a shell prompt get status.
fn typed_agents_group() -> SettingGroup {
    SettingGroup::new().title("Agents at the prompt").item(
        switch_row(
            "Agent status for agents typed at the prompt",
            "Claude Code and Copilot CLI started by typing claude or copilot in a bash, zsh or \
             PowerShell tab show their status on the tab, as in their own tabs. Off: they run \
             as typed, without status. Applies to newly started shells.",
            SettingsField::new(
                |settings| settings.typed_agent_status.is_on(),
                |settings, value| settings.typed_agent_status = FeatureSwitch::new(value),
            ),
        )
        .keywords([
            "claude", "copilot", "agent", "status", "shell", "hooks", "typed",
        ]),
    )
}

/// The `ui_theme` setting: the dark or the light UI.
fn ui_theme_row() -> SettingItem {
    let options = [
        (UiTheme::Dark, "Dark"),
        (UiTheme::Light, "Light"),
        (UiTheme::Sepia, "Sepia"),
    ]
    .map(|(theme, label)| DropdownOption::new(theme.as_str(), label));
    dropdown_row(
        "Theme",
        "The colors of the sidebar, panes, menus and settings, and of the terminal unless \
         Terminal colors says otherwise.",
        DropdownChoices::new(options, |value| format!("{value} (unknown)").into()),
        SettingsField::new(
            |settings| settings.ui_theme.as_str().to_owned(),
            |settings, value| settings.ui_theme = UiTheme::from_name(&value).unwrap_or_default(),
        ),
    )
}

/// The `terminal_colors` setting: the terminal's colors follow the theme or stay fixed.
fn terminal_colors_row() -> SettingItem {
    let options = [
        (TerminalColors::MatchTheme, "Match theme"),
        (TerminalColors::Dark, "Dark"),
        (TerminalColors::Light, "Light"),
        (TerminalColors::Sepia, "Sepia"),
    ]
    .map(|(colors, label)| DropdownOption::new(colors.as_str(), label));
    dropdown_row(
        "Terminal colors",
        "The terminal's text and background colors, in every tab. Match theme uses the Theme's \
         colors; programs that set their own colors keep them.",
        DropdownChoices::new(options, |value| format!("{value} (unknown)").into()),
        SettingsField::new(
            |settings| settings.terminal_colors.as_str().to_owned(),
            |settings, value| {
                settings.terminal_colors = TerminalColors::from_name(&value).unwrap_or_default();
            },
        ),
    )
}

/// The `clipboard_writes` setting: terminal OSC 52 writes, not native clipboard access.
fn clipboard_writes_row() -> SettingItem {
    let options = [
        (ClipboardPolicy::Ask, "Ask"),
        (ClipboardPolicy::Allow, "Allow"),
        (ClipboardPolicy::Deny, "Deny"),
    ]
    .map(|(policy, label)| DropdownOption::new(policy.as_str(), label));
    dropdown_row(
        "Clipboard writes from programs",
        "Controls terminal clipboard writes (OSC 52, e.g. tmux or vim). Ask: a notice above \
         the terminal waits for Allow, Deny or \
         \"Always for this tab\". Allow or Deny applies to every tab without asking, and Deny \
         also overrides \"Always for this tab\". Native clipboard writes by programs such as \
         Claude Code and Copilot CLI are outside this control and cannot be blocked.",
        DropdownChoices::new(options, |value| format!("{value} (unknown)").into()),
        SettingsField::new(
            |settings| settings.clipboard_writes.as_str().to_owned(),
            |settings, value| {
                settings.clipboard_writes = ClipboardPolicy::from_name(&value).unwrap_or_default();
            },
        ),
    )
    .keywords([
        "clipboard",
        "copy",
        "osc 52",
        "paste",
        "selection",
        "permission",
    ])
}

/// The Workspace page: the automatic tab snapshot and what it keeps per tab.
fn workspace_groups() -> Vec<SettingGroup> {
    vec![
        SettingGroup::new().title("Tabs").items([
            switch_row(
                "Restore previous tabs",
                "Reopen the tabs from the last close at start. Off: a fresh default tab, and the \
             saved tabs are neither read nor updated (tabs.json is kept, so turning this on \
             again restores it at a later start). Takes effect at the next start; saving \
             stops at once. Window size and position are separate and still saved.",
                SettingsField::new(
                    |settings| settings.restore_tabs.is_on(),
                    |settings, value| settings.restore_tabs = FeatureSwitch::new(value),
                ),
            )
            .keywords(["tabs", "session", "reopen", "startup", "snapshot"]),
            bound_row(
                "Remember last shell command",
                "Save each shell tab's last command with the tabs and offer it as dimmed text \
             after a restart (needs Inline suggestions too). Off: no new command is captured \
             or saved and none is offered; commands already saved are kept, not erased.",
                SettingsField::new(
                    |settings| settings.remember_last_command.is_on(),
                    |settings, value| settings.remember_last_command = FeatureSwitch::new(value),
                ),
                dependent_switch_control_all(vec![
                    (
                        "Command history",
                        Rc::new(|settings: &Settings| settings.command_history.is_on()),
                    ),
                    (
                        "Restore previous tabs",
                        Rc::new(|settings: &Settings| settings.restore_tabs.is_on()),
                    ),
                ]),
            )
            .keywords(["last command", "suggestion", "session", "history"]),
            bound_row(
                "Restart running commands",
                "Save the command each shell tab is still running when the window closes \
             (a dev server, a watcher) and run it again in that tab once its shell shows its \
             prompt at the next start. Only shells that report their command line (Bash, \
             Zsh, Fish, PowerShell); typing before the prompt cancels it. Off: nothing is \
             saved or run.",
                SettingsField::new(
                    |settings| settings.restart_running_commands.is_on(),
                    |settings, value| settings.restart_running_commands = FeatureSwitch::new(value),
                ),
                dependent_switch_control_all(vec![(
                    "Restore previous tabs",
                    Rc::new(|settings: &Settings| settings.restore_tabs.is_on()),
                )]),
            )
            .keywords([
                "restart", "rerun", "running", "command", "session", "startup",
            ]),
        ]),
        SettingGroup::new().title("Files").item(
            switch_row(
                "File explorer and viewer",
                "Show the file explorer and the file viewer (Ctrl+Shift+|, the title bar \
                 button, Ctrl+clicked file links). Off: both panes are hidden and their \
                 buttons and shortcut do nothing, no folders are scanned or watched and no \
                 files loaded, open files are closed (you are asked first when one has unsaved \
                 edits; Cancel keeps this on), and file links offer to open the file with \
                 the system's application. Pane widths are kept.",
                SettingsField::new(
                    |settings| settings.file_panes.is_on(),
                    |settings, value| settings.file_panes = FeatureSwitch::new(value),
                ),
            )
            .keywords(["files", "explorer", "viewer", "editor", "panes", "folder"]),
        ),
    ]
}

/// The Notifications page. Sound and long-command switches join it in later steps.
fn notification_groups() -> Vec<SettingGroup> {
    vec![
        SettingGroup::new().title("Toasts").item(
            switch_row(
                "In-app notifications",
                "Show a toast when a background tab's agent needs attention, is ready for review \
             or exits. Off: no such toasts, except when an agent fails or crashes; status \
             dots, attention badges and the sidebar status stay. Toasts for your own actions \
             (such as save errors) and persistent warnings always show. Sound is a separate \
             setting.",
                SettingsField::new(
                    |settings| settings.in_app_notifications.is_on(),
                    |settings, value| settings.in_app_notifications = FeatureSwitch::new(value),
                ),
            )
            .keywords(["toast", "notification", "agent", "alert", "popup"]),
        ),
        SettingGroup::new()
            .title("System notifications")
            .item(system_merge_requests_row()),
    ]
}

/// "Merge request notifications" (disabled while the Merge Requests page's switch is off).
fn system_merge_requests_row() -> SettingItem {
    gated_switch_row(
        "Merge request notifications",
        "Also send merge request alerts and reminders to the system's notifications while the \
         window isn't active, so you see them from another app. They show merge request titles, \
         on the lock screen too if your system does. The system must allow notifications from \
         Agent Workspace.",
        SettingsField::new(
            |settings| settings.system_merge_request_notifications.is_on(),
            |settings, value| {
                settings.system_merge_request_notifications = FeatureSwitch::new(value);
            },
        ),
        settings_file::merge_requests_page,
    )
    .keywords(["gitlab", "merge", "desktop", "windows", "toast"])
}

/// Command history, its two dependent switches, and the actions that delete what it kept.
fn command_history_group() -> SettingGroup {
    let master: Rc<dyn Fn(&Settings) -> bool> =
        Rc::new(|settings| settings.command_history.is_on());
    SettingGroup::new().title("Command history").items([
        switch_row(
            "Command history",
            "Collect the commands you run into Bowarp's history. Off: nothing is recorded in \
                 memory or on disk, and there is no history popup, inline suggestion or saved \
                 last command. Your shell's own history is unchanged, and working-directory \
                 tracking, agent status and busy-close warnings keep working. Stored history is \
                 kept, not erased.",
            SettingsField::new(
                |settings| settings.command_history.is_on(),
                |settings, value| settings.command_history = FeatureSwitch::new(value),
            ),
        )
        .keywords(["history", "commands", "record", "suggestions"]),
        bound_row(
            "History popup",
            "Open the HISTORY list with Up at a shell prompt. Off: no panel and Up goes to \
                 the shell. Commands are still recorded while Command history is on.",
            SettingsField::new(
                |settings| settings.history_popup.is_on(),
                |settings, value| settings.history_popup = FeatureSwitch::new(value),
            ),
            dependent_switch_control("Command history", master.clone()),
        )
        .keywords(["history", "up", "panel", "list"]),
        bound_row(
            "Inline suggestions",
            "Show the rest of the newest matching command as dimmed text after the cursor, \
                 accepted with Right, End or Tab, including the last session's command. Off: \
                 no ghost text and those keys go to the shell; shell plugins are unchanged.",
            SettingsField::new(
                |settings| settings.inline_suggestions.is_on(),
                |settings, value| settings.inline_suggestions = FeatureSwitch::new(value),
            ),
            dependent_switch_control("Command history", master),
        )
        .keywords(["ghost", "autosuggest", "completion", "history"]),
        clear_action_row(
            "Clear history",
            "Delete every command in Bowarp's history, in memory and in history.jsonl. \
                 Tabs' saved last commands are separate.",
            "Clear history",
            "Clear the command history?",
            "Every stored command is deleted. This can't be undone.",
            "Command history cleared",
            history::clear,
        ),
        clear_action_row(
            "Clear saved session commands",
            "Forget the last command saved for each tab, so none is offered after a \
                 restart. Saved commands are never run automatically.",
            "Clear saved commands",
            "Clear saved session commands?",
            "The last command saved in each tab is deleted. This can't be undone.",
            "Saved session commands cleared",
            history::clear_saved_session_commands,
        ),
    ])
}

/// A row with one button that, after a confirmation, runs `action` and says it was done.
fn clear_action_row(
    title: &'static str,
    description: &'static str,
    label: &'static str,
    question: &'static str,
    warning: &'static str,
    done: &'static str,
    action: fn(&mut App) -> history::Cleared,
) -> SettingItem {
    SettingItem::new(
        title,
        SettingField::render(move |_, _, _| {
            Button::new(title)
                .label(label)
                .outline()
                .small()
                .on_click(move |_, window, cx| {
                    window.open_alert_dialog(cx, move |alert, _, _| {
                        alert
                            .title(question)
                            .description(warning)
                            .ok_text("Clear")
                            .ok_variant(ButtonVariant::Danger)
                            .show_cancel(true)
                            .on_ok(move |_, window, cx| {
                                let cleared = action(cx);
                                window
                                    .spawn(cx, async move |cx| {
                                        let notification = match cleared.await {
                                            Ok(()) => Notification::success(done),
                                            Err(message) => Notification::error(message),
                                        };
                                        cx.update(|window, cx| {
                                            window.push_notification(notification, cx)
                                        })
                                    })
                                    .detach();
                                true
                            })
                    });
                })
        }),
    )
    .description(description)
    .keywords(["delete", "erase", "forget", "history"])
}

fn agent_arguments_group(launchers: &[Launcher]) -> SettingGroup {
    let mut group = SettingGroup::new().title("Agent launch arguments");
    for agent in workspace_model::agents() {
        let setting = agent.argument_setting();
        let id = agent.cli_selector();
        let label = setting.caption;
        let placeholder = setting.placeholder;
        let field = SettingsField::new(
            move |settings| settings.agent_arguments(agent).to_owned(),
            move |settings, value| settings.set_agent_arguments(agent, value),
        );
        let path = launchers
            .iter()
            .find(|launcher| launcher.id == id)
            .and_then(|launcher| launcher.program.as_deref())
            .map_or_else(|| "Not installed".into(), |path| path.display().to_string());
        group = group.item(
            text_row(
                label,
                format!(
                    "{path}\nExtra arguments for new tabs, after the app's own arguments. \
                Quotes group words; no shell expansion. Put Windows paths in single quotes \
                (for example 'C:\\Users\\me\\settings.json') or double each backslash. \
                Restored tabs keep their original arguments."
                ),
                placeholder,
                field,
            )
            .keywords(["launcher", "permissions", "mode", "command line", "path"]),
        );
    }
    group
}

fn tab_card_group() -> SettingGroup {
    let mut group = SettingGroup::new().title("Tab hover card").item(switch_row(
        "Tab hover card",
        "Show details beside a hovered tab. Turning every piece off also hides the card; \
         the switch keeps its value. Group cards are unchanged.",
        SettingsField::new(
            |settings| settings.tab_card.enabled,
            |settings, value| settings.tab_card.enabled = value,
        ),
    ));
    type Piece = (
        TabCardField,
        &'static str,
        &'static str,
        fn(&Settings) -> bool,
        fn(&mut Settings, bool),
    );
    let pieces: [Piece; 6] = [
        (
            TabCardField::Status,
            "Status",
            "Status chip, command and elapsed working or running time.",
            |s| s.tab_card.status,
            |s, v| s.tab_card.status = v,
        ),
        (
            TabCardField::Location,
            "Location",
            "Full folder and git branch.",
            |s| s.tab_card.location,
            |s, v| s.tab_card.location = v,
        ),
        (
            TabCardField::Changes,
            "Changes",
            "Lines added in the working tree (+N from git diff).",
            |s| s.tab_card.changes,
            |s, v| s.tab_card.changes = v,
        ),
        (
            TabCardField::ChangedFiles,
            "Changed files",
            "The changed files under +N, clickable to open (needs Changes).",
            |s| s.tab_card.changed_files,
            |s, v| s.tab_card.changed_files = v,
        ),
        (
            TabCardField::ProgramTitle,
            "Program title",
            "The program's title when a custom tab name hides it.",
            |s| s.tab_card.program_title,
            |s, v| s.tab_card.program_title = v,
        ),
        (
            TabCardField::SessionKind,
            "Session kind",
            "Kind icon, agent or shell name, and agent mode.",
            |s| s.tab_card.session_kind,
            |s, v| s.tab_card.session_kind = v,
        ),
    ];
    for (field, title, description, get, set) in pieces {
        group = group.item(
            bound_row(
                title,
                description,
                SettingsField::new(get, set),
                card_piece_control(field),
            )
            .keywords(["tab", "hover", "card", "sidebar"]),
        );
    }
    group
}

/// A hover card row's switch: it needs the card, and `+N` and the changed files need git
/// status too.
fn card_piece_control(field: TabCardField) -> Control<bool> {
    dependent_switch_control_all(card_piece_parents(field))
}

/// The options a hover card row needs, in the order the caption names the first one off.
fn card_piece_parents(field: TabCardField) -> Vec<(&'static str, Rc<ParentFn>)> {
    let mut parents: Vec<(&'static str, Rc<ParentFn>)> = vec![(
        "Tab hover card",
        Rc::new(|settings: &Settings| settings.tab_card.enabled),
    )];
    if matches!(field, TabCardField::Changes | TabCardField::ChangedFiles) {
        parents.push((
            GIT_STATUS_TITLE,
            Rc::new(|settings: &Settings| settings.git_status.is_on()),
        ));
    }
    parents
}

/// Reads whether a parent option is on.
type ParentFn = dyn Fn(&Settings) -> bool;

/// The control of a switch row that needs another option: while `parent` reads false the
/// switch is disabled, keeps its value, and a caption names `parent_name` (see
/// [`DependentState`]). The next steps' history switches use it too.
pub fn dependent_switch_control(parent_name: &'static str, parent: Rc<ParentFn>) -> Control<bool> {
    dependent_switch_control_all(vec![(parent_name, parent)])
}

/// Like [`dependent_switch_control`] for a switch that needs several options: the caption
/// names the first of `parents` (in order) that is off.
pub fn dependent_switch_control_all(parents: Vec<(&'static str, Rc<ParentFn>)>) -> Control<bool> {
    Rc::new(move |checked, binding, _, cx| {
        let binding = binding.clone();
        let settings = settings_file::settings(cx);
        let states: Vec<_> = parents
            .iter()
            .map(|(name, parent)| (*name, parent(settings)))
            .collect();
        let state = DependentState::requiring(&states);
        let switch = Switch::new("switch")
            .checked(checked)
            .disabled(!state.enabled)
            .on_click(move |checked: &bool, _, cx| binding.save(*checked, cx));
        div()
            .flex()
            .flex_col()
            .items_end()
            .gap_0p5()
            .child(switch)
            .children(state.caption.map(|caption| {
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(caption)
            }))
            .into_any_element()
    })
}

/// The `default_shell` setting: "Automatic" (empty) or one of the installed shells, shown by
/// its menu name and saved by its [`Launcher::id`]. A value typed in the file shows as the
/// shell it picks (`Zsh` as Zsh), one that isn't installed as "(not found)".
fn default_shell_row(launchers: Rc<[Launcher]>) -> SettingItem {
    let automatic = launcher::automatic_shell(&launchers).map_or_else(
        || SharedString::from("Automatic"),
        |shell| format!("Automatic ({})", shell.label).into(),
    );
    let options: Vec<_> = std::iter::once(DropdownOption::new("", automatic))
        .chain(launcher::installed_shells(&launchers).map(|shell| {
            DropdownOption::new(shell.id.clone(), shell.label.clone())
                .icon(sidebar::launcher_icon(shell.icon))
        }))
        .collect();
    let automatic_is = if cfg!(windows) {
        "Git Bash when installed"
    } else {
        "your login shell ($SHELL); when the list doesn't hold it, Ctrl+Shift+T opens the first \
         shell listed"
    };
    dropdown_row(
        "Default shell",
        format!(
            "The shell the + menu lists first and Ctrl+Shift+T opens, also for the first tab \
             when no tabs are saved. Automatic is {automatic_is}. Tabs already open keep their \
             shell."
        ),
        DropdownChoices::new(options, |name| format!("{name} (not found)").into()),
        SettingsField::new(
            move |settings| {
                settings.default_shell().map_or_else(String::new, |value| {
                    launcher::configured_shell(&launchers, value)
                        .map_or_else(|| value.to_owned(), |shell| shell.id.clone())
                })
            },
            |settings, id| settings.default_shell = id,
        ),
    )
    .keywords([
        "terminal",
        "bash",
        "zsh",
        "powershell",
        "new tab",
        "program",
    ])
}

/// The pages, opening on `start`'s.
fn settings_view(launchers: Rc<[Launcher]>, start: SettingsStart, cx: &App) -> SettingsView {
    let pages = [
        ("Appearance", appearance_groups()),
        ("Terminal", terminal_groups(launchers)),
        ("Workspace", workspace_groups()),
        ("Notifications", notification_groups()),
        ("Git", git_groups()),
        (
            MERGE_REQUESTS_PAGE,
            merge_requests::merge_request_groups(cx),
        ),
        ("Remote hosts", remote_hosts::remote_host_groups(cx)),
        ("Keyboard", keyboard::keyboard_groups(cx)),
        ("About", about_groups(cx)),
    ];
    let page_ix = match start {
        SettingsStart::First => 0,
        SettingsStart::MergeRequests => pages
            .iter()
            .position(|(title, _)| *title == MERGE_REQUESTS_PAGE)
            .unwrap_or_default(),
    };
    SettingsView::new("settings-page")
        .default_selected_index(SelectIndex {
            page_ix,
            group_ix: None,
        })
        .pages(pages.map(|(title, groups)| page(title, groups)))
}

/// A page of `groups`. The setting module hides a page without a row: each page needs one.
fn page(title: &'static str, groups: Vec<SettingGroup>) -> SettingPage {
    SettingPage::new(title).groups(groups)
}

/// Formatted once: the page is built again at each render of the workspace.
static VERSION: LazyLock<SharedString> = LazyLock::new(|| about::version().into());
/// Read once for the same reason: `current_exe` reads `/proc/self/exe` (a syscall).
static EXECUTABLE: LazyLock<SharedString> = LazyLock::new(|| {
    std::env::current_exe()
        .map(|path| path.display().to_string().into())
        .unwrap_or_else(|_| "Unknown".into())
});

fn about_groups(cx: &App) -> Vec<SettingGroup> {
    let version = VERSION.clone();
    let folder = settings_file::file(cx)
        .path()
        .and_then(|path| path.parent())
        .map(|folder| SharedString::from(folder.display().to_string()))
        .unwrap_or_else(|| "None (no home folder): settings are not saved".into());
    let executable = EXECUTABLE.clone();
    vec![
        SettingGroup::new().title(about::APP_NAME).items([
            SettingItem::new(
                "Version",
                SettingField::render(move |_, _, _| {
                    let copied = version.clone();
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_sm()
                        .child(version.clone())
                        .child(
                            Button::new("copy-version")
                                .icon(IconName::Copy)
                                .ghost()
                                .xsmall()
                                .tooltip("Copy version")
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        copied.to_string(),
                                    ));
                                }),
                        )
                }),
            )
            .description("Quote it in bug reports.")
            .keywords(["build", "commit", "release"]),
            SettingItem::new(
                "Config folder",
                SettingField::render(move |_, _, _| div().text_sm().child(folder.clone())),
            )
            .description("Holds settings.json, tabs.json and window.json.")
            // Under the title: a path is too long to share the line.
            .layout(Axis::Vertical)
            .keywords(["path", "directory", "configuration"]),
            SettingItem::new(
                "Executable",
                SettingField::render(move |_, _, _| div().text_sm().child(executable.clone())),
            )
            .description("The running copy, when several are installed.")
            .layout(Axis::Vertical)
            .keywords(["path", "binary", "exe", "install"]),
            SettingItem::new(
                "Repository",
                SettingField::render(|_, _, _| {
                    Link::new("repository")
                        .href(about::REPOSITORY)
                        .text_sm()
                        .child(about::REPOSITORY)
                }),
            )
            .keywords(["source", "github", "website"]),
        ]),
        SettingGroup::new().title("Diagnostics").item(
            switch_row(
                "Performance readout",
                "Shows frames per second, the slowest frame, and this app's CPU and memory in \
                 the title bar, refreshed every second. Does nothing when off.",
                SettingsField::new(
                    |settings| settings.performance_readout.is_on(),
                    |settings, value| settings.performance_readout = FeatureSwitch::new(value),
                ),
            )
            .keywords(["fps", "frames", "cpu", "memory", "performance", "debug"]),
        ),
    ]
}

/// One banner per error: the file is ignored (load), the last change wasn't saved, or a
/// `"keybindings"` entry is skipped (see `keymap`).
fn file_banners(cx: &App) -> Vec<AnyElement> {
    let file = settings_file::file(cx);
    let path = file
        .path()
        .map(|path| path.display().to_string())
        .unwrap_or_default();
    let mut banners = Vec::new();
    if let Some(error) = file.load_error() {
        let message = format!(
            "{path} can't be read, so the default settings apply: {error}. Fix it in the \
             file, or change a setting here to move it to settings.json.bak."
        );
        banners.push(
            Alert::error("settings-load-error", message)
                .banner()
                .into_any_element(),
        );
    }
    if let Some(error) = file.save_error() {
        let message = format!(
            "The settings could not be saved to {path}: {error}. Changes apply until the app \
             closes."
        );
        banners.push(
            Alert::error("settings-save-error", message)
                .banner()
                .into_any_element(),
        );
    }
    for (index, problem) in keymap::problems(cx).iter().enumerate() {
        banners.push(
            Alert::warning(
                ("keybindings-problem", index),
                format!("Keyboard shortcut {problem} The other \"keybindings\" apply."),
            )
            .banner()
            .into_any_element(),
        );
    }
    banners
}

/// Sets a row's field to a value (see [`Binding`]).
type SetValue<T> = Rc<dyn Fn(T, &mut App)>;

/// How a row's control changes its field (see [`bound_row`]): [`Binding::apply`] for each
/// step of a gesture, [`Binding::save`] once when it ends.
pub struct Binding<T> {
    /// Tells this row's keyed states apart from other rows' (see [`Binding::state_key`]).
    key: SharedString,
    apply: SetValue<T>,
    save: SetValue<T>,
}

impl<T> Clone for Binding<T> {
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            apply: self.apply.clone(),
            save: self.save.clone(),
        }
    }
}

impl<T> Binding<T> {
    /// Apply `value` live for this run without writing the file (`settings_file::preview`):
    /// for each step of a gesture (a slider moved). [`Binding::save`] must end the gesture.
    pub fn apply(&self, value: T, cx: &mut App) {
        (self.apply)(value, cx);
    }

    /// Apply `value` and save it to the file (`settings_file::update`): once per gesture (a
    /// switch or dropdown change, a slider released, a text field left or Enter pressed).
    pub fn save(&self, value: T, cx: &mut App) {
        (self.save)(value, cx);
    }

    /// A key for `Window::use_keyed_state`, unique to this row (built from its title), for a
    /// control's entities (an `InputState`, a `SliderState`); `name` tells them apart. The
    /// state lives while the page shows, so it is built again from the value after that.
    pub fn state_key(&self, name: &str) -> SharedString {
        format!("{}-{name}", self.key).into()
    }
}

/// Draws a row's control: given the current value and how to change it.
pub type Control<T> = Rc<dyn Fn(T, &Binding<T>, &mut Window, &mut App) -> AnyElement>;

type ReadSetting<T> = Rc<dyn Fn(&Settings) -> T>;
type WriteSetting<T> = Rc<dyn Fn(&mut Settings, T)>;

/// The read/write pair for one setting, shared by every row control.
pub struct SettingsField<T> {
    get: ReadSetting<T>,
    set: WriteSetting<T>,
}

impl<T> SettingsField<T> {
    pub fn new(
        get: impl Fn(&Settings) -> T + 'static,
        set: impl Fn(&mut Settings, T) + 'static,
    ) -> Self {
        Self {
            get: Rc::new(get),
            set: Rc::new(set),
        }
    }
}

/// A row bound to a field of `Settings`: `get` reads it, `set` writes it. `control` draws the
/// value and changes it through its [`Binding`] (live with `apply`, to the file with `save`).
/// "Reset to default" shows under the control, and the page's reset includes the row, while
/// the value differs from `get(&Settings::default())`. Titles must differ between rows: they
/// key the rows' control states.
pub fn bound_row<T: Clone + PartialEq + 'static>(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    field: SettingsField<T>,
    control: Control<T>,
) -> SettingItem {
    let title = title.into();
    let SettingsField { get, set } = field;
    let binding = Binding {
        key: format!("settings-row-{title}").into(),
        apply: Rc::new({
            let set = set.clone();
            move |value, cx| settings_file::preview(cx, |settings| set(settings, value))
        }),
        save: Rc::new({
            let set = set.clone();
            move |value, cx| settings_file::update(cx, |settings| set(settings, value))
        }),
    };
    let reset: Rc<dyn Fn(&mut App)> = Rc::new({
        let get = get.clone();
        move |cx| {
            let default = get(&Settings::default());
            settings_file::update(cx, |settings| set(settings, default));
        }
    });
    let is_dirty: Rc<dyn Fn(&App) -> bool> = Rc::new({
        let get = get.clone();
        move |cx| get(settings_file::settings(cx)) != get(&Settings::default())
    });
    let field = SettingField::render({
        let (reset, is_dirty) = (reset.clone(), is_dirty.clone());
        move |_, window, cx| {
            let value = get(settings_file::settings(cx));
            let reset = reset.clone();
            div()
                .flex()
                .flex_col()
                .items_end()
                .gap_1()
                .child(control(value, &binding, window, cx))
                .when(is_dirty(cx), |column| {
                    column.child(
                        Button::new("reset")
                            .label("Reset to default")
                            .ghost()
                            .xsmall()
                            .on_click(move |_, _, cx| reset(cx)),
                    )
                })
        }
    });
    SettingItem::new(
        title,
        field.on_reset(move |cx| is_dirty(cx), move |_, cx| reset(cx)),
    )
    .description(description.into())
}

/// A switch row for a `bool` field of `Settings` (see [`bound_row`]); each click saves.
pub fn switch_row(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    field: SettingsField<bool>,
) -> SettingItem {
    gated_switch_row(title, description, field, |_| true)
}

/// A [`switch_row`] drawn disabled, its value kept, while `enabled` is false (its page's
/// switch is off).
pub fn gated_switch_row(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    field: SettingsField<bool>,
    enabled: fn(&App) -> bool,
) -> SettingItem {
    bound_row(
        title,
        description,
        field,
        Rc::new(move |checked, binding, _, cx| {
            let binding = binding.clone();
            Switch::new("switch")
                .checked(checked)
                .disabled(!enabled(cx))
                .on_click(move |checked: &bool, _, cx| binding.save(*checked, cx))
                .into_any_element()
        }),
    )
}

/// A text field row for a `String` field of `Settings` (see [`bound_row`]): saved when the
/// field loses the keyboard or on Enter, not per key.
pub fn text_row(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    placeholder: impl Into<SharedString>,
    field: SettingsField<String>,
) -> SettingItem {
    gated_text_row(title, description, placeholder, field, |_| true)
}

/// A [`text_row`] drawn disabled, its value kept, while `enabled` is false (its page's switch
/// is off).
pub fn gated_text_row(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    placeholder: impl Into<SharedString>,
    field: SettingsField<String>,
    enabled: fn(&App) -> bool,
) -> SettingItem {
    let placeholder = placeholder.into();
    bound_row(
        title,
        description,
        field,
        Rc::new(move |value, binding, window, cx| {
            let field = text_field(value, binding, placeholder.clone(), window, cx);
            field.disabled(!enabled(cx)).into_any_element()
        }),
    )
}

/// A text field's input, kept across renders (see [`Binding::state_key`]).
struct TextField {
    input: Entity<InputState>,
    committed: String,
    _events: Subscription,
}

fn text_field(
    value: String,
    binding: &Binding<String>,
    placeholder: SharedString,
    window: &mut Window,
    cx: &mut App,
) -> Input {
    let state = window.use_keyed_state(binding.state_key("input"), cx, |window, cx| {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .default_value(value.clone())
        });
        // Removing the page drops this keyed state before its input can deliver Blur.
        let save = binding.clone();
        cx.on_release(move |state: &mut TextField, cx| {
            let value = state.input.read(cx).value().to_string();
            if value != state.committed {
                save.save(value, cx);
            }
        })
        .detach();
        let binding = binding.clone();
        let events = cx.subscribe(
            &input,
            move |state: &mut TextField, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    let value = input.read(cx).value().to_string();
                    state.committed = value.clone();
                    binding.save(value, cx);
                }
            },
        );
        TextField {
            input,
            committed: value.clone(),
            _events: events,
        }
    });
    let input = state.read(cx).input.clone();
    // Focus can leave before Blur is delivered: keep the draft until the handler commits it.
    let typing = input.read(cx).focus_handle(cx).is_focused(window);
    let pending = input.read(cx).value().as_ref() != state.read(cx).committed.as_str();
    if !typing && !pending && input.read(cx).value().as_ref() != value.as_str() {
        state.update(cx, |state, _| state.committed = value.clone());
        input.update(cx, |input, cx| input.set_value(value, window, cx));
    }
    Input::new(&input).small().w_64()
}

/// A color row for a hex `String` field of `Settings` (see [`bound_row`]), empty for the
/// default: `default` is shown then, or "Theme" without one. A color picked while the picker is
/// open (a slider dragged) applies live; it is saved once the picker closes.
pub fn color_row(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    default: Option<RgbaColor>,
    field: SettingsField<String>,
) -> SettingItem {
    bound_row(
        title,
        description,
        field,
        Rc::new(move |value, binding, window, cx| {
            let shown = RgbaColor::parse(&value).or(default);
            color_field(shown, binding, window, cx)
        }),
    )
}

/// A color picker's state, kept across renders (see [`Binding::state_key`]).
struct ColorField {
    picker: Entity<ColorPickerState>,
    /// A color applied live while the picker is open, saved when it closes.
    unsaved: Option<String>,
    _subscriptions: [Subscription; 2],
}

fn color_field(
    shown: Option<RgbaColor>,
    binding: &Binding<String>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let state = window.use_keyed_state(binding.state_key("color"), cx, |window, cx| {
        let picker = cx.new(|cx| {
            let picker = ColorPickerState::new(window, cx);
            match shown {
                Some(color) => picker.default_value(to_hsla(color)),
                None => picker,
            }
        });
        // Removing the page drops this keyed state before the picker can close.
        let save = binding.clone();
        cx.on_release(move |state: &mut ColorField, cx| {
            if let Some(color) = state.unsaved.take() {
                save.save(color, cx);
            }
        })
        .detach();
        let apply = binding.clone();
        let changes = cx.subscribe(
            &picker,
            move |state: &mut ColorField, _, event: &ColorPickerEvent, cx| {
                let ColorPickerEvent::Change(Some(color)) = event else {
                    return;
                };
                let color = from_hsla(*color).to_hex();
                apply.apply(color.clone(), cx);
                state.unsaved = Some(color);
            },
        );
        let save = binding.clone();
        let closes = cx.observe(&picker, move |state: &mut ColorField, picker, cx| {
            if picker.read(cx).is_open() {
                return;
            }
            if let Some(color) = state.unsaved.take() {
                save.save(color, cx);
            }
        });
        ColorField {
            picker,
            unsaved: None,
            _subscriptions: [changes, closes],
        }
    });
    let field = state.read(cx);
    let picker = field.picker.clone();
    // A value changed elsewhere (reset, the file reloaded) shows, unless one is being picked.
    let picking = field.unsaved.is_some() || picker.read(cx).is_open();
    if !picking && picker.read(cx).value().map(from_hsla) != shown {
        picker.update(cx, |picker, cx| match shown {
            Some(color) => picker.set_value(to_hsla(color), window, cx),
            None => picker.clear_value(window, cx),
        });
    }
    ColorSelect::new(&picker)
        .placeholder("Theme")
        .small()
        .w_64()
        .into_any_element()
}

/// A slider's bounds and step (see [`slider_row`]).
#[derive(Clone, Copy)]
pub struct SliderRange {
    pub min: f32,
    pub max: f32,
    pub step: f32,
    /// Written after the value (`"%"`); empty for none.
    pub unit: &'static str,
}

/// A slider row for an `f32` field of `Settings` (see [`bound_row`]), with the value written
/// next to it: applied live while dragged, saved once when released. A value outside `range`
/// (set in the file) shows with the thumb at the end.
pub fn slider_row(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    range: SliderRange,
    field: SettingsField<f32>,
) -> SettingItem {
    gated_slider_row(title, description, range, field, |_| true)
}

/// A [`slider_row`] drawn disabled, its value kept, while `enabled` is false (its feature's
/// switch is off).
pub fn gated_slider_row(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    range: SliderRange,
    field: SettingsField<f32>,
    enabled: fn(&App) -> bool,
) -> SettingItem {
    bound_row(
        title,
        description,
        field,
        Rc::new(move |value, binding, window, cx| {
            let disabled = !enabled(cx);
            slider_field(value, (range, disabled), binding, window, cx)
        }),
    )
}

/// A slider's state, kept across renders (see [`Binding::state_key`]).
struct SliderField {
    slider: Entity<SliderState>,
    _events: Subscription,
}

/// `range` with whether the slider is disabled.
fn slider_field(
    value: f32,
    (range, disabled): (SliderRange, bool),
    binding: &Binding<f32>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let shown = value.clamp(range.min, range.max);
    let slider = use_slider(range, shown, binding, window, cx);
    sync_slider(&slider, shown, window, cx);
    div()
        .flex()
        .items_center()
        .gap_3()
        // `Slider` is `flex_1` (zero basis): in the row's content-sized `items_end` column
        // that collapses it to its thumb (since gpui-kit 0.10), so it keeps its fixed width.
        .child(Slider::new(&slider).disabled(disabled).flex_none().w_48())
        .child(
            div()
                .map(|label| match range.unit.len() {
                    0 => label.w_8(),
                    // A symbol ("%").
                    1 | 2 => label.w_10(),
                    // A word (" min").
                    _ => label.w_16(),
                })
                .text_sm()
                .text_right()
                .child(format!("{value}{}", range.unit)),
        )
        .into_any_element()
}

fn use_slider(
    range: SliderRange,
    shown: f32,
    binding: &Binding<f32>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<SliderState> {
    let state = window.use_keyed_state(binding.state_key("slider"), cx, |_, cx| {
        let slider = cx.new(|_| {
            SliderState::new()
                .min(range.min)
                .max(range.max)
                .step(range.step)
                .default_value(shown)
        });
        let binding = binding.clone();
        let events = cx.subscribe(&slider, move |_, _, event: &SliderEvent, cx| match event {
            SliderEvent::Change(value) => binding.apply(value.start(), cx),
            SliderEvent::Release(value) => binding.save(value.start(), cx),
        });
        SliderField {
            slider,
            _events: events,
        }
    });
    state.read(cx).slider.clone()
}

fn sync_slider(slider: &Entity<SliderState>, shown: f32, window: &mut Window, cx: &mut App) {
    // A value changed elsewhere (reset, the file reloaded) moves the thumb.
    if slider.read(cx).value().start() != shown {
        slider.update(cx, |slider, cx| slider.set_value(shown, window, cx));
    }
}

/// One choice of a [`dropdown_row`]: the value saved, the label shown, and an optional icon.
#[derive(Clone)]
pub struct DropdownOption {
    pub value: SharedString,
    pub label: SharedString,
    pub icon: Option<Icon>,
}

impl DropdownOption {
    pub fn new(value: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            icon: None,
        }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
}

pub struct DropdownChoices {
    options: Rc<[DropdownOption]>,
    unlisted: Rc<dyn Fn(&str) -> SharedString>,
    state: Option<Rc<StateFn>>,
}

impl DropdownChoices {
    pub fn new(
        options: impl Into<Rc<[DropdownOption]>>,
        unlisted: impl Fn(&str) -> SharedString + 'static,
    ) -> Self {
        Self {
            options: options.into(),
            unlisted: Rc::new(unlisted),
            state: None,
        }
    }

    /// Read at each draw: whether the dropdown can be changed now and the caption under it.
    /// Disabled, it keeps its value (as a switch that needs another option does).
    pub fn state(mut self, state: impl Fn(&App) -> ControlState + 'static) -> Self {
        self.state = Some(Rc::new(state));
        self
    }
}

/// Whether a row's control can be changed now, and a caption under it (why it can't, or a
/// note about the chosen value).
pub struct ControlState {
    pub enabled: bool,
    pub caption: Option<SharedString>,
}

type StateFn = dyn Fn(&App) -> ControlState;

/// A dropdown row for a `String` field of `Settings` (see [`bound_row`]): a button showing the
/// chosen option's label that opens a menu of `options`; picking one saves it at once. A
/// value that isn't one of them (set in the file) shows as `unlisted(value)`.
pub fn dropdown_row(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    choices: DropdownChoices,
    field: SettingsField<String>,
) -> SettingItem {
    let DropdownChoices {
        options,
        unlisted,
        state,
    } = choices;
    bound_row(
        title,
        description,
        field,
        Rc::new(move |value: String, binding, _, cx| {
            let chosen = options.iter().find(|option| option.value == value.as_str());
            let label = chosen.map_or_else(|| unlisted(&value), |option| option.label.clone());
            let (options, binding) = (options.clone(), binding.clone());
            let state = state.as_ref().map_or(
                ControlState {
                    enabled: true,
                    caption: None,
                },
                |state| state(cx),
            );
            // The id keys the menu's open state: unique per row (see `Binding::state_key`).
            let button = Button::new(binding.state_key("dropdown"))
                .label(label)
                .when_some(chosen.and_then(|option| option.icon.clone()), Button::icon)
                .dropdown_caret(true)
                .outline()
                .small();
            let caption = state.caption.map(|caption| {
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(caption)
            });
            // Disabled: no menu at all, so a click can't open it.
            if !state.enabled {
                return with_caption(button.disabled(true), caption);
            }
            let button = button.dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let menu = options.iter().fold(menu, |menu, option| {
                    let binding = binding.clone();
                    let picked = option.value.to_string();
                    menu.item(
                        PopupMenuItem::new(option.label.clone())
                            .when_some(option.icon.clone(), PopupMenuItem::icon)
                            .checked(option.value == value.as_str())
                            .on_click(move |_, _, cx| binding.save(picked.clone(), cx)),
                    )
                });
                // The check on the right: on the left an option's icon would hide it.
                menu.check_side(Side::Right).scrollable(true)
            });
            with_caption(button, caption)
        }),
    )
}

/// A row's control with an optional caption under it, right-aligned.
fn with_caption(control: impl IntoElement, caption: Option<Div>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .items_end()
        .gap_0p5()
        .child(control)
        .children(caption)
        .into_any_element()
}
