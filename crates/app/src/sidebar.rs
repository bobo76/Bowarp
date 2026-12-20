use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Duration;

use agent_status::AgentMode;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenu};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Animation, AnimationExt, AnyElement, App, ClickEvent, Context, Div, FontWeight, Hsla,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Transformation, Window, div, linear_color_stop,
    linear_gradient, percentage, pulsating_between, px, rgb,
};
use workspace_model::{
    AgentId, Attention, FileChange, GroupId, LauncherIcon, SessionKind, TabColor, exit_failed,
    exit_label, format_clock, format_lap,
};

use crate::assets::{
    BASH_ICON, DEBIAN_ICON, FISH_ICON, GIT_BRANCH_ICON, GIT_ICON, LINUX_ICON, PIN_ICON,
    POWERSHELL_ICON, PROMPT_ICON, SERVER_ICON, UBUNTU_ICON, UNPLUG_ICON, ZSH_ICON,
};
use crate::light_theme;
use crate::shortcuts;
use crate::workspace_view::{CloseTab, select_tab_action};

pub const SIDEBAR_WIDTH: f32 = 240.;
/// Tab rows are tall enough for the name, the detail line and a large session icon.
const TAB_ROW_HEIGHT: f32 = 56.;
/// The tab row's menu and close buttons (two xsmall icon buttons), drawn over the end of the
/// name and detail lines while the row is hovered.
/// Their right padding matches the row's, which the text column already ends inside.
const TAB_BUTTONS_WIDTH: f32 = 40.;
/// The fade from the text to the buttons' background.
const TAB_BUTTONS_FADE: f32 = 24.;
const GROUP_ROW_HEIGHT: f32 = 40.;
const GROUP_CARD_WIDTH: f32 = 240.;
const TAB_CARD_WIDTH: f32 = 280.;
const ICON_TILE_SIZE: f32 = 32.;
const SESSION_ICON_SIZE: f32 = 18.;
const DETAIL_ICON_SIZE: f32 = 11.;
const KIND_ICON_SIZE: f32 = 12.;
const ATTENTION_ICON_SIZE: f32 = 13.;
/// A tab's subagent count: the detail line's text size, in a box two digits wide so a second
/// digit doesn't move the name.
const SUBAGENT_COUNT_SIZE: f32 = 12.;
const SUBAGENT_COUNT_WIDTH: f32 = 16.;
const SUBAGENT_ROW_HEIGHT: f32 = 22.;
/// Subagent rows start under the tab's name: the row's left padding, icon tile and gap.
const SUBAGENT_LIST_INSET: f32 = 12. + ICON_TILE_SIZE + 12.;
const GROUP_CHEVRON_SIZE: f32 = 14.;
const GROUP_COLOR_SIZE: f32 = 8.;
const STATUS_DOT_SIZE: f32 = 7.;
const BADGE_SIZE: f32 = 12.;
const DONE_BADGE_SIZE: f32 = 16.;
const BADGE_OFFSET: f32 = -3.;
const CHECK_MARK_SIZE: f32 = 8.;
const HINT_ROW_HEIGHT: f32 = 28.;
const DRAG_PREVIEW_INSET: f32 = 24.;
const DRAG_PREVIEW_HEIGHT: f32 = 32.;
const COLOR_STRIPE_INSET: f32 = 12.;
const COLOR_STRIPE_WIDTH: f32 = 3.;
const COLOR_STRIPE_OFFSET: f32 = 2.;
const DROP_LINE_HEIGHT: f32 = 2.;
const SECTION_HEADING_HEIGHT: f32 = 24.;
/// Added lines in the hover card, as in a diff.
const ADDED_GREEN: u32 = 0x3fb950;
/// One breath of the Running badge, between these opacities. It repaints at most
/// `RUNNING_PULSE_FPS` times a second, only while a pulsing badge is drawn, and only for the
/// first `RUNNING_PULSE_FOR` of a command.
const RUNNING_PULSE: Duration = Duration::from_millis(2000);
const RUNNING_PULSE_OPACITY: (f32, f32) = (0.35, 1.);
const RUNNING_PULSE_FPS: f32 = 10.;
/// How often working spinners turn a step, all on one shared tick (the workspace's
/// `SpinnerClock`), only while one is drawn. Each repaint redraws the whole window, so the
/// rate is kept low.
pub const WORKING_SPIN_TICK: Duration = Duration::from_millis(250);
/// The spinner's positions in one turn (90 degrees apart).
pub const WORKING_SPIN_STEPS: u8 = 4;

/// A tab's status, shown as a badge on its icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabStatus {
    /// An agent is working on a prompt.
    Working,
    /// An agent waits for a permission decision or an answer.
    NeedsAttention,
    /// An unread completed turn, not a claim that the agent's work is correct.
    ReadyForReview,
    /// An agent finished and waits for the next prompt.
    Idle,
    /// A command typed at a shell's prompt runs (shell integration).
    Running,
    /// A session without agent status printed output recently.
    Active,
    /// A session without agent status has been quiet for a while.
    Quiet,
    /// A quiet Claude Code session while status hooks are off: its silence says nothing.
    Unavailable,
    /// The program ended, with its exit code when one is available.
    Exited(Option<i32>),
    /// A remote tab lost its connection: its program may still run on its host.
    Disconnected,
}

impl TabStatus {
    /// The status color for the current theme: the light-mode themes use darker tones, which
    /// stay readable on their tinted sidebars.
    fn color(self, cx: &App) -> Hsla {
        if self.failed_exit() {
            return light_theme::active_palette(cx).map_or(cx.theme().danger, |palette| {
                light_theme::hsla(palette.failed_exit)
            });
        }
        let Some(palette) = light_theme::active_palette(cx) else {
            return self.dark_color();
        };
        light_theme::hsla(palette.status[self.palette_slot()])
    }

    fn dark_color(self) -> Hsla {
        match self {
            Self::Working => rgb(0x4c9aff),
            Self::NeedsAttention => rgb(0xf5a524),
            Self::ReadyForReview | Self::Idle => rgb(0x3fb950),
            Self::Running => rgb(0x2dd4bf),
            Self::Active => rgb(0xc9d1d9),
            Self::Quiet | Self::Unavailable | Self::Disconnected => rgb(0x545d68),
            // Raised from the Quiet grey to >= 3:1 against the sidebar, selected or not.
            Self::Exited(_) => rgb(0x6e7681),
        }
        .into()
    }

    /// Index into `light_theme::Palette::status`.
    fn palette_slot(self) -> usize {
        match self {
            Self::Working => 0,
            Self::NeedsAttention => 1,
            Self::ReadyForReview | Self::Idle => 2,
            Self::Running => 3,
            Self::Active => 4,
            Self::Quiet | Self::Unavailable | Self::Disconnected => 5,
            Self::Exited(_) => 6,
        }
    }

    /// The program ended with a nonzero exit code, or without one.
    fn failed_exit(self) -> bool {
        matches!(self, Self::Exited(code) if exit_failed(code))
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Working => "Working",
            Self::NeedsAttention => "Needs attention",
            Self::ReadyForReview => "Ready for review",
            Self::Idle => "Idle",
            Self::Running => "Running",
            Self::Active => "Recent output",
            Self::Quiet => "No recent output",
            Self::Unavailable => "Status unavailable",
            Self::Exited(_) => "Exited",
            Self::Disconnected => "Disconnected",
        }
    }

    /// Whether a tab going from `before` to this status asks for the user's eye: it turned
    /// Needs attention or Ready for review, or, as the selected tab (which shows Ready for
    /// review only when marked from the tab menu), its agent finished a turn.
    pub fn wants_user_after(self, before: Self) -> bool {
        before != self
            && (matches!(self, Self::NeedsAttention | Self::ReadyForReview)
                || (before == Self::Working && self == Self::Idle))
    }

    /// What "jump to the next tab needing attention" makes of this status.
    pub fn attention(self) -> Option<Attention> {
        match self {
            Self::NeedsAttention => Some(Attention::Needed),
            Self::ReadyForReview => Some(Attention::Done),
            Self::Working
            | Self::Idle
            | Self::Running
            | Self::Active
            | Self::Quiet
            | Self::Unavailable
            | Self::Exited(_)
            | Self::Disconnected => None,
        }
    }
}

/// The color of the Needs attention badge, warning triangle and chip.
pub fn attention_color(cx: &App) -> Hsla {
    TabStatus::NeedsAttention.color(cx)
}

pub fn kind_icon(kind: SessionKind) -> Icon {
    kind.agent()
        .map_or_else(|| Icon::new(IconName::SquareTerminal), agent_icon)
}

fn agent_icon(agent: AgentId) -> Icon {
    let presentation = &agent.definition().presentation;
    let icon = Icon::empty().path(presentation.icon_asset);
    match presentation.tint_rgb {
        Some(tint) => icon.text_color(rgb(tint)),
        None => icon,
    }
}

/// Icon of a new-tab menu entry.
pub fn launcher_icon(icon: LauncherIcon) -> Icon {
    let path = match icon {
        LauncherIcon::Agent(agent) => return agent_icon(agent),
        LauncherIcon::Shell | LauncherIcon::CommandPrompt => PROMPT_ICON,
        LauncherIcon::PowerShell => POWERSHELL_ICON,
        LauncherIcon::GitBash => GIT_ICON,
        LauncherIcon::Bash => BASH_ICON,
        LauncherIcon::Zsh => ZSH_ICON,
        LauncherIcon::Fish => FISH_ICON,
        LauncherIcon::Ubuntu => UBUNTU_ICON,
        LauncherIcon::Debian => DEBIAN_ICON,
        LauncherIcon::Linux => LINUX_ICON,
    };
    Icon::empty().path(path)
}

pub fn tab_color(color: TabColor) -> Hsla {
    match color {
        TabColor::Red => rgb(0xf87171),
        TabColor::Orange => rgb(0xfb923c),
        TabColor::Yellow => rgb(0xfacc15),
        TabColor::Green => rgb(0x4ade80),
        TabColor::Blue => rgb(0x60a5fa),
        TabColor::Pink => rgb(0xf472b6),
        TabColor::Purple => rgb(0xa78bfa),
    }
    .into()
}

/// Builds the tab menu, shown from the row's `⋮` button and on right-click.
pub type MenuBuilder = Rc<dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu>;

/// The second line of a tab row.
pub enum TabDetail {
    /// The folder is in a git repository: its branch (or abbreviated commit).
    Branch(SharedString),
    /// The folder, with the home folder shortened to `~`.
    Folder(SharedString),
}

/// What a sidebar row shows for one tab.
pub struct TabRow {
    pub index: usize,
    pub kind: SessionKind,
    pub name: SharedString,
    pub detail: Option<TabDetail>,
    /// The tab runs on a remote host: a server icon starts the second line.
    pub remote: bool,
    pub status: TabStatus,
    /// Whether a Running badge pulses rather than stays still.
    pub pulse: RunningPulse,
    /// The spinner left of the name, at its step out of `WORKING_SPIN_STEPS` (0 when still);
    /// see [`working_spinner`].
    pub spinner: Option<u8>,
    /// The tab's running subagents, when it has any: their count after the name,
    /// which folds their list in and out.
    pub subagents: Option<SubagentChip>,
    pub selected: bool,
    /// The selected row while the tab list has the keyboard: drawn with a focus ring.
    pub focused: bool,
    /// The tab's menu is open: its buttons stay shown while the pointer is on the menu.
    pub menu_open: bool,
    pub pinned: bool,
    /// The tab's own color, else its group's.
    pub color: Option<TabColor>,
    /// Shown in place of the name while the tab is being renamed.
    pub name_editor: Option<AnyElement>,
}

/// The chip on a tab row whose agent runs subagents.
pub struct SubagentChip {
    pub count: usize,
    /// How many wait for the user.
    pub waiting: usize,
    pub expanded: bool,
    pub on_toggle: ToggleSubagents,
}

/// Folds a tab's subagent list out or in.
pub type ToggleSubagents = Rc<dyn Fn(&mut Window, &mut App)>;

/// One row of a tab's folded-out subagent list.
pub struct SubagentItem {
    pub label: SharedString,
    /// The subagent's type, shown after a description.
    pub kind: Option<SharedString>,
    pub waiting: bool,
}

/// Whether an activity indicator (the Running badge, the working spinner) moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunningPulse {
    Animated,
    Still,
}

/// Where a dragged tab would land, drawn on the row under the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropMarker {
    Above,
    Below,
    /// Into the group whose header is under the mouse.
    Inside,
}

/// The value carried while a tab row is dragged; it also renders the row that follows the
/// mouse.
#[derive(Clone)]
pub struct DraggedTab {
    pub id: u64,
    pub kind: SessionKind,
    pub name: SharedString,
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .flex()
            .items_center()
            .gap_2()
            .w(px(SIDEBAR_WIDTH - DRAG_PREVIEW_INSET))
            .h(px(DRAG_PREVIEW_HEIGHT))
            .px_2()
            .rounded_md()
            .border_1()
            .border_color(theme.drag_border)
            .bg(theme.sidebar_accent)
            .text_color(theme.sidebar_accent_foreground)
            .text_sm()
            .opacity(0.9)
            .child(kind_icon(self.kind).small())
            .child(single_line(self.name.clone()))
    }
}

/// The value carried while a group header is dragged; it also renders the header that follows
/// the mouse.
#[derive(Clone)]
pub struct DraggedGroup {
    pub id: GroupId,
    pub name: SharedString,
    pub color: Option<TabColor>,
    pub tab_count: usize,
}

impl Render for DraggedGroup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let count = match self.tab_count {
            1 => "1 tab".to_string(),
            count => format!("{count} tabs"),
        };
        div()
            .flex()
            .items_center()
            .gap_2()
            .w(px(SIDEBAR_WIDTH - DRAG_PREVIEW_INSET))
            .h(px(DRAG_PREVIEW_HEIGHT))
            .px_2()
            .rounded_md()
            .border_1()
            .border_color(theme.drag_border)
            .bg(theme.sidebar_accent)
            .text_color(theme.sidebar_accent_foreground)
            .text_sm()
            .opacity(0.9)
            .when_some(self.color, |preview, color| {
                preview.child(
                    div()
                        .flex_none()
                        .size(px(GROUP_COLOR_SIZE))
                        .rounded_full()
                        .bg(tab_color(color)),
                )
            })
            .child(single_line(self.name.clone()))
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(count),
            )
    }
}

/// The thin line between two sidebar rows, the full width of the sidebar.
pub fn row_divider(cx: &App) -> impl IntoElement {
    div().flex_none().h(px(1.)).bg(cx.theme().sidebar_border)
}

/// Wraps a sidebar row so it can show where a dragged tab would land.
pub fn drop_slot(row: impl IntoElement, marker: Option<DropMarker>, cx: &App) -> Div {
    let theme = cx.theme();
    // The line sits inside the row, against the divider: a line reaching past the row would be
    // painted over by the divider and the next row (children paint in order).
    let line = || {
        div()
            .absolute()
            .left_1()
            .right_1()
            .h(px(DROP_LINE_HEIGHT))
            .rounded_full()
            .bg(theme.drag_border)
    };
    let slot = div().relative().child(row);
    match marker {
        None => slot,
        Some(DropMarker::Above) => slot.child(line().top_0()),
        Some(DropMarker::Below) => slot.child(line().bottom_0()),
        Some(DropMarker::Inside) => slot.child(
            div()
                .absolute()
                .inset_0()
                .border_1()
                .border_color(theme.drag_border)
                .bg(theme.drop_target),
        ),
    }
}

/// A hovered row's background: weaker than the selected row's accent so the two stay apart.
pub fn hover_background(cx: &App) -> Hsla {
    let theme = cx.theme();
    crate::window_background::panel_background(
        theme.sidebar.blend(theme.sidebar_accent.opacity(0.5)),
        cx,
    )
}

/// The row's background, which the badge ring copies so the badge reads as cut out of the
/// icon: `normal`, or `hovered` while the row (group `row_group`) is hovered.
struct RowBackground {
    normal: Hsla,
    hovered: Hsla,
    row_group: SharedString,
}

/// The Running badge's dot, pulsing or still.
fn running_dot(color: Hsla, pulse: RunningPulse, index: usize) -> AnyElement {
    let dot = div().size_full().rounded_full().bg(color);
    if pulse == RunningPulse::Still {
        return dot.into_any_element();
    }
    dot.with_animation(
        ("running-badge", index),
        Animation::new(RUNNING_PULSE)
            .repeat_synced()
            .with_easing(pulsating_between(
                RUNNING_PULSE_OPACITY.0,
                RUNNING_PULSE_OPACITY.1,
            ))
            .with_max_fps(RUNNING_PULSE_FPS),
        |dot, opacity| dot.opacity(opacity),
    )
    .into_any_element()
}

/// Whether a Running badge pulses: animation is allowed (a hardware GPU, see
/// [`pulse_allowed`], the window shown, and the "Activity animations" switch on) and the
/// command is within its first seconds.
pub fn running_pulse(may_animate: bool, pulsing: bool) -> RunningPulse {
    if may_animate && pulsing {
        RunningPulse::Animated
    } else {
        RunningPulse::Still
    }
}

/// The spinner a row shows left of its name: a working Copilot tab, or a working Claude Code tab
/// whose custom name hides its own animated title (`title_hidden`). `motion` is whether it
/// turns (see [`running_pulse`]).
pub fn working_spinner(
    kind: SessionKind,
    status: TabStatus,
    title_hidden: bool,
    motion: RunningPulse,
) -> Option<RunningPulse> {
    (kind.shows_working_spinner(title_hidden) && status == TabStatus::Working).then_some(motion)
}

/// The working spinner: a ring with a gap, turned `step` quarter turns.
fn spinner_icon(step: u8, cx: &App) -> Icon {
    let turn = f32::from(step) / f32::from(WORKING_SPIN_STEPS);
    Icon::new(IconName::LoaderCircle)
        .size(px(ATTENTION_ICON_SIZE))
        .text_color(TabStatus::Working.color(cx))
        .transform(Transformation::rotate(percentage(turn)))
}

/// The subagent count, a bare number: orange while one waits for the user, else in the Working
/// color. Still, and the same whether the list is out or folded in.
fn subagent_count(chip: &SubagentChip, cx: &App) -> impl IntoElement {
    let color = if chip.waiting > 0 {
        attention_color(cx)
    } else {
        TabStatus::Working.color(cx)
    };
    div()
        .flex_none()
        .min_w(px(SUBAGENT_COUNT_WIDTH))
        .text_size(px(SUBAGENT_COUNT_SIZE))
        .line_height(px(SUBAGENT_COUNT_SIZE))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color)
        .child(chip.count.to_string())
}

/// The chevron and the count: folds the tab's subagent list in or out.
fn subagent_chip(chip: &SubagentChip, index: usize, muted: Hsla, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    let chevron = if chip.expanded {
        IconName::ChevronDown
    } else {
        IconName::ChevronRight
    };
    let mut tooltip = match chip.count {
        1 => "1 subagent running".to_string(),
        count => format!("{count} subagents running"),
    };
    if chip.waiting > 0 {
        tooltip.push_str(&format!(", {} waiting for you", chip.waiting));
    }
    tooltip.push_str(if chip.expanded {
        "\nClick to hide the list"
    } else {
        "\nClick to show the list"
    });
    let tooltip = SharedString::from(tooltip);
    let toggle = chip.on_toggle.clone();
    let chevron_color = if chip.waiting > 0 {
        attention_color(cx)
    } else {
        muted
    };
    div()
        .id(("subagents", index))
        .debug_selector(move || format!("sidebar-subagents-{index}"))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(2.))
        .px_1()
        .rounded_sm()
        .hover(|style| style.bg(theme.secondary))
        .child(
            Icon::new(chevron)
                .size(px(DETAIL_ICON_SIZE))
                .text_color(chevron_color),
        )
        .child(subagent_count(chip, cx))
        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            toggle(window, cx);
        })
}

/// A tab's folded-out subagents, under its row; `step` turns their spinners.
pub fn subagent_list(index: usize, items: Vec<SubagentItem>, step: u8, cx: &App) -> Stateful<Div> {
    let muted = cx.theme().muted_foreground;
    div()
        .id(("subagent-list", index))
        .debug_selector(move || format!("sidebar-subagent-list-{index}"))
        .flex()
        .flex_col()
        .pl(px(SUBAGENT_LIST_INSET))
        .pr_2()
        .pb_1()
        .text_xs()
        .children(items.into_iter().map(|item| {
            let mark = if item.waiting {
                Icon::new(IconName::TriangleAlert)
                    .size(px(DETAIL_ICON_SIZE))
                    .text_color(attention_color(cx))
            } else {
                spinner_icon(step, cx).size(px(DETAIL_ICON_SIZE))
            };
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .min_w_0()
                .h(px(SUBAGENT_ROW_HEIGHT))
                .child(div().flex_none().child(mark))
                .child(single_line(item.label))
                .children(item.kind.map(|kind| {
                    div()
                        .flex_none()
                        .max_w(px(SIDEBAR_WIDTH / 3.))
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_color(muted)
                        .child(kind)
                }))
        }))
}

/// Whether Running badges may pulse in `window`: not on a software-emulated GPU (a VM, remote
/// X, Xvfb), where every frame costs CPU. `AGENTWS_FORCE_PULSE` set makes debug builds pulse
/// anyway, to check the pulse under Xvfb.
pub fn pulse_allowed(window: &Window) -> bool {
    static FORCE: OnceLock<bool> = OnceLock::new();
    let forced = cfg!(debug_assertions)
        && *FORCE.get_or_init(|| std::env::var_os("AGENTWS_FORCE_PULSE").is_some());
    forced
        || !window
            .gpu_specs()
            .is_some_and(|specs| specs.is_software_emulated)
}

/// The badge on the icon's bottom-right corner. Quiet and Unavailable sessions get none. The
/// Running badge pulses when `pulse` is set; `index` tells the rows' animations apart.
fn status_badge(
    status: TabStatus,
    pulse: RunningPulse,
    index: usize,
    background: &RowBackground,
    cx: &App,
) -> Option<AnyElement> {
    let color = status.color(cx);
    let ring = background.normal;
    let hovered = background.hovered;
    let badge = div()
        .absolute()
        .right(px(BADGE_OFFSET))
        .bottom(px(BADGE_OFFSET))
        .rounded_full()
        .border_2()
        .border_color(ring)
        .group_hover(background.row_group.clone(), |style| {
            style.border_color(hovered)
        });
    let badge = match status {
        TabStatus::Quiet | TabStatus::Unavailable => return None,
        TabStatus::ReadyForReview => badge
            .flex()
            .items_center()
            .justify_center()
            .size(px(DONE_BADGE_SIZE))
            .bg(color)
            .child(
                Icon::new(IconName::Check)
                    .size(px(CHECK_MARK_SIZE))
                    .text_color(ring),
            ),
        // Unlike Exited: the program may still run, and the tab can reconnect.
        TabStatus::Disconnected => badge
            .flex()
            .items_center()
            .justify_center()
            .size(px(DONE_BADGE_SIZE))
            .bg(color)
            .child(
                Icon::empty()
                    .path(UNPLUG_ICON)
                    .size(px(CHECK_MARK_SIZE))
                    .text_color(ring),
            ),
        // The dot fades over the ring color, so the icon never shows through it.
        TabStatus::Running => badge
            .size(px(BADGE_SIZE))
            .bg(ring)
            .group_hover(background.row_group.clone(), |style| style.bg(hovered))
            .child(running_dot(color, pulse, index)),
        // A cross, so a failure isn't told by color alone.
        TabStatus::Exited(_) if status.failed_exit() => badge
            .flex()
            .items_center()
            .justify_center()
            .size(px(DONE_BADGE_SIZE))
            .bg(color)
            .child(
                Icon::new(IconName::Close)
                    .size(px(CHECK_MARK_SIZE))
                    .text_color(ring),
            ),
        TabStatus::Exited(_) => badge
            .size(px(BADGE_SIZE))
            .bg(ring)
            .group_hover(background.row_group.clone(), |style| style.bg(hovered))
            .child(
                div()
                    .size_full()
                    .rounded_full()
                    .border_1()
                    .border_color(color),
            ),
        _ => badge.size(px(BADGE_SIZE)).bg(color),
    };
    Some(badge.into_any_element())
}

/// The session icon in a rounded square, with the status badge.
fn session_icon(row: &TabRow, background: &RowBackground, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    div()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(ICON_TILE_SIZE))
        .rounded_md()
        .bg(theme.secondary)
        .child(kind_icon(row.kind).size(px(SESSION_ICON_SIZE)))
        .children(status_badge(
            row.status, row.pulse, row.index, background, cx,
        ))
}

/// The row's second line: the server icon on a remote tab, then the branch or folder (none
/// while a remote tab's folder isn't known yet).
fn detail_line(detail: Option<TabDetail>, remote: bool, color: Hsla) -> impl IntoElement {
    let (icon, text) = match detail {
        Some(TabDetail::Branch(branch)) => (Some(GIT_BRANCH_ICON), Some(branch)),
        Some(TabDetail::Folder(folder)) => (None, Some(folder)),
        None => (None, None),
    };
    let icons = [remote.then_some(SERVER_ICON), icon];
    div()
        .flex()
        .items_center()
        .gap_1()
        .min_w_0()
        .text_xs()
        .text_color(color)
        .children(
            icons
                .into_iter()
                .flatten()
                .map(|path| detail_icon(path, color)),
        )
        .children(text.map(single_line))
}

fn detail_icon(path: &'static str, color: Hsla) -> Icon {
    Icon::empty()
        .path(path)
        .size(px(DETAIL_ICON_SIZE))
        .text_color(color)
}

/// Text cut with an ellipsis when it does not fit.
fn single_line(text: SharedString) -> impl IntoElement {
    div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .text_ellipsis()
        .whitespace_nowrap()
        .child(text)
}

/// The first line: working spinner or attention triangle, name and pin, or the name editor
/// while renaming.
fn name_line(row: &mut TabRow, muted: Hsla, cx: &App) -> impl IntoElement {
    let line = div()
        .flex()
        .items_center()
        .gap_1()
        .min_w_0()
        .text_sm()
        // The subagent chip ends the line: keep it clear of the buttons so it stays clickable.
        .when(row.subagents.is_some(), |line| {
            line.pr(px(TAB_BUTTONS_FADE + TAB_BUTTONS_WIDTH))
        });
    if let Some(editor) = row.name_editor.take() {
        return line.child(editor);
    }
    line.children(row.spinner.map(|step| spinner_icon(step, cx)))
        .when(row.status == TabStatus::NeedsAttention, |line| {
            line.child(
                Icon::new(IconName::TriangleAlert)
                    .size(px(ATTENTION_ICON_SIZE))
                    .text_color(attention_color(cx)),
            )
        })
        .child(single_line(row.name.clone()))
        .when(row.pinned, |line| {
            line.child(
                Icon::empty()
                    .path(PIN_ICON)
                    .size(px(DETAIL_ICON_SIZE))
                    .text_color(muted),
            )
        })
        .children(
            row.subagents
                .as_ref()
                .map(|chip| subagent_chip(chip, row.index, muted, cx)),
        )
}

pub fn tab_row(
    mut row: TabRow,
    on_select: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    menu: MenuBuilder,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    let group = SharedString::from(format!("tab-{}", row.index));
    let (background, foreground, hovered) = row_colors(row.selected, cx);
    let muted = theme.muted_foreground;
    let row_background = RowBackground {
        normal: background,
        hovered,
        row_group: group.clone(),
    };

    let context_menu = menu.clone();
    let renaming = row.name_editor.is_some();

    div()
        .id(("tab", row.index))
        .debug_selector(move || format!("sidebar-tab-{}", row.index))
        .group(group.clone())
        .relative()
        .flex()
        .items_center()
        .gap_3()
        .h(px(TAB_ROW_HEIGHT))
        .pl_3()
        .pr_2()
        .bg(background)
        .text_color(foreground)
        .hover(|style| style.bg(hovered))
        .on_click(on_select)
        .when_some(row.color, |tab, color| {
            tab.child(
                div()
                    .absolute()
                    .left(px(COLOR_STRIPE_OFFSET))
                    .top(px(COLOR_STRIPE_INSET))
                    .bottom(px(COLOR_STRIPE_INSET))
                    .w(px(COLOR_STRIPE_WIDTH))
                    .rounded_full()
                    .bg(tab_color(color)),
            )
        })
        .child(session_icon(&row, &row_background, cx))
        .child(
            div()
                .debug_selector(move || format!("sidebar-tab-text-{}", row.index))
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(name_line(&mut row, muted, cx))
                .when(row.detail.is_some() || row.remote, |lines| {
                    lines.child(detail_line(row.detail.take(), row.remote, muted))
                }),
        )
        // Not over the name editor: they would cover the end of the name being typed.
        .when(!renaming, |tab| {
            tab.child(tab_buttons(&row, &row_background, on_close, menu, cx))
        })
        .when(row.focused, |tab| {
            // Last, so it draws over the row's content; it takes no mouse events.
            tab.child(focus_ring(theme.ring))
        })
        .context_menu(move |popup, window, cx| context_menu(popup, window, cx))
}

/// The menu and close buttons, over the end of the row's text on a fade to the row's
/// background. Shown while the row is hovered or its menu is open.
fn tab_buttons(
    row: &TabRow,
    background: &RowBackground,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    menu: MenuBuilder,
    cx: &App,
) -> impl IntoElement {
    let index = row.index;
    div()
        .debug_selector(move || format!("sidebar-tab-buttons-{index}"))
        .absolute()
        .top_0()
        .bottom_0()
        .right_0()
        .flex()
        .when(!row.menu_open, |overlay| {
            overlay
                .invisible()
                .group_hover(background.row_group.clone(), |style| style.visible())
        })
        .child(buttons_fade(background))
        .child(on_row_background(
            menu_and_close(row.index, on_close, menu, cx),
            background,
        ))
}

fn menu_and_close(
    index: usize,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    menu: MenuBuilder,
    cx: &App,
) -> Div {
    div()
        .flex()
        .items_center()
        .h_full()
        .pr_2()
        .child(
            Button::new(("tab-menu", index))
                .icon(IconName::EllipsisVertical)
                .ghost()
                .xsmall()
                .tooltip("Tab menu")
                .dropdown_menu(move |popup, window, cx| menu(popup, window, cx)),
        )
        .child(
            Button::new(("close-tab", index))
                .icon(IconName::Close)
                .ghost()
                .xsmall()
                .tooltip(shortcuts::with_shortcut("Close", &CloseTab, cx))
                .on_click(on_close),
        )
}

/// The fade from transparent to the row's background, left of the buttons.
fn buttons_fade(background: &RowBackground) -> impl IntoElement {
    let fade = |color: Hsla| {
        let cover = opaque(color);
        linear_gradient(
            90.,
            linear_color_stop(cover.opacity(0.), 0.),
            linear_color_stop(cover, 1.),
        )
    };
    let hovered = fade(background.hovered);
    div()
        .w(px(TAB_BUTTONS_FADE))
        .h_full()
        .bg(fade(background.normal))
        .group_hover(background.row_group.clone(), |style| style.bg(hovered))
}

/// `element` on the row's background, made opaque so the text under it doesn't show through
/// when the sidebar is translucent.
fn on_row_background(element: Div, background: &RowBackground) -> Div {
    let hovered = opaque(background.hovered);
    element
        .bg(opaque(background.normal))
        .group_hover(background.row_group.clone(), |style| style.bg(hovered))
}

fn opaque(color: Hsla) -> Hsla {
    Hsla { a: 1., ..color }
}

/// The ring a row shows while the tab list has the keyboard on it.
fn focus_ring(color: Hsla) -> Div {
    div().absolute().inset_0().border_2().border_color(color)
}

/// The Ctrl+number shortcut that selects the tab at `index`, if it has one.
pub fn tab_shortcut(index: usize, cx: &App) -> Option<String> {
    shortcuts::shortcut_text(select_tab_action(index)?, cx)
}

/// What the hover card next to a tab row shows.
#[derive(Clone)]
pub struct TabCard {
    pub index: usize,
    pub name: SharedString,
    pub status: Option<TabStatus>,
    pub mode: Option<AgentMode>,
    /// How long the agent has been working on the current turn, shown in the status chip.
    pub working_for: Option<Duration>,
    /// How long the shell's command has run, shown below the chip ("Running for 2:14").
    pub running_for: Option<Duration>,
    /// The command a shell runs, shown in the Running chip.
    pub running_label: Option<SharedString>,
    /// A remote tab's host: its name from the settings, else as the tab was given it.
    pub host: Option<SharedString>,
    /// The full folder, with the home folder shortened to `~`.
    pub folder: Option<SharedString>,
    pub branch: Option<SharedString>,
    /// The program's title, which a custom tab name hides in the row.
    pub title: Option<SharedString>,
    pub kind: Option<SessionKind>,
    /// The session kind, or the shell's name.
    pub kind_label: Option<SharedString>,
    /// Lines added in the working tree, once `git diff` has answered.
    pub lines_added: Option<u64>,
    /// The first changed files of the working tree, listed under `+N`.
    pub changes: Vec<CardChange>,
    /// How many more changed files there are than listed.
    pub more_changes: usize,
}

/// A changed file in a hover card: clicking it opens it in the tab's viewer.
#[derive(Clone)]
pub struct CardChange {
    pub path: PathBuf,
    /// The path relative to the tab's folder when it is inside, else shortened.
    pub label: SharedString,
    pub change: FileChange,
    pub added: Option<u64>,
    pub removed: Option<u64>,
}

/// Opens a file of a hover card's change list in the tab's viewer.
pub type OpenChangedFile = Rc<dyn Fn(&Path, &mut Window, &mut App)>;

/// The letter and color marking a changed file, as in `git status` (the explorer uses the
/// color alone).
pub fn change_mark(change: FileChange, cx: &App) -> (&'static str, Hsla) {
    let theme = cx.theme();
    match change {
        FileChange::Modified => ("M", theme.warning),
        FileChange::Added => ("A", theme.success),
        FileChange::Untracked => ("U", theme.success),
        FileChange::Deleted => ("D", theme.danger),
        FileChange::Conflicted => ("!", theme.danger),
    }
}

/// One changed file: its mark, its path cut at the start, and `+a −r`. Deleted files can't be
/// opened.
fn change_row(
    index: usize,
    change: CardChange,
    open_file: &OpenChangedFile,
    cx: &App,
) -> impl IntoElement {
    let (letter, color) = change_mark(change.change, cx);
    let muted = cx.theme().muted_foreground;
    let counts = match (change.added, change.removed) {
        (Some(added), Some(removed)) => Some((added, removed)),
        _ => None,
    };
    let open = (change.change != FileChange::Deleted).then(|| open_file.clone());
    let path = change.path;
    div()
        .id(("card-change", index))
        .flex()
        .items_center()
        .gap_1p5()
        .min_w_0()
        .px_1()
        .rounded_sm()
        .text_xs()
        .child(div().flex_none().w(px(10.)).text_color(color).child(letter))
        .child(single_line(change.label))
        .children(counts.map(|(added, removed)| {
            div()
                .flex()
                .flex_none()
                .gap_1()
                .ml_auto()
                .when(added > 0, |row| {
                    row.child(
                        div()
                            .text_color(rgb(ADDED_GREEN))
                            .child(format!("+{added}")),
                    )
                })
                .when(removed > 0, |row| {
                    row.child(div().text_color(muted).child(format!("−{removed}")))
                })
        }))
        .when_some(open, |row, open| {
            row.cursor_pointer()
                .hover(|row| row.bg(cx.theme().list_hover))
                .tooltip(|window, cx| Tooltip::new("Open in the viewer").build(window, cx))
                .on_click(move |_, window, cx| open(&path, window, cx))
        })
}

/// The status as a colored chip: mark and label, with the lap time while working
/// ("Working · 2m 14s") or the command while running ("Running · make test").
fn status_chip(
    status: TabStatus,
    working_for: Option<Duration>,
    running_label: Option<SharedString>,
    cx: &App,
) -> impl IntoElement {
    let color = status.color(cx);
    let mark = status_mark(status, cx);
    div()
        .flex()
        .items_center()
        .gap_1()
        .min_w_0()
        .px_1p5()
        .py_0p5()
        .rounded_sm()
        .bg(color.opacity(0.15))
        .text_xs()
        .text_color(color)
        .child(div().flex_none().child(mark))
        .child(div().flex_none().child(chip_label(status)))
        .children(working_for.map(|lap| format!("· {}", format_lap(lap))))
        .children(running_label.map(|command| single_line(format!("· {command}").into())))
}

pub fn tab_card(card: TabCard, open_file: OpenChangedFile, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    div()
        .flex()
        .flex_col()
        .gap_1()
        .w(px(TAB_CARD_WIDTH))
        .text_sm()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .mb_0p5()
                .gap_2()
                .child(single_line(card.name))
                .children(tab_shortcut(card.index, cx).map(|shortcut| {
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(muted)
                        .child(shortcut)
                })),
        )
        .children(
            card.status
                .map(|status| status_chip(status, card.working_for, card.running_label, cx)),
        )
        .children(card.mode.map(|mode| {
            div()
                .text_xs()
                .text_color(muted)
                .child(format!("Mode: {}", mode.label()))
        }))
        .children(card.running_for.map(|running| {
            div()
                .text_xs()
                .text_color(muted)
                .child(format!("Running for {}", format_clock(running)))
        }))
        .children(card.host.map(|host| {
            div()
                .flex()
                .items_center()
                .gap_1()
                .min_w_0()
                .child(detail_icon(SERVER_ICON, theme.foreground).flex_none())
                .child(single_line(host))
        }))
        // The whole folder, wrapped rather than cut: its end is the part that tells tabs apart.
        .children(card.folder.map(|folder| div().child(folder)))
        .children(
            card.branch.map(|branch| {
                detail_line(Some(TabDetail::Branch(branch)), false, theme.foreground)
            }),
        )
        .children(
            card.title
                .map(|title| div().text_color(muted).child(single_line(title))),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .text_xs()
                .text_color(muted)
                .children(
                    card.kind
                        .map(|kind| kind_icon(kind).size(px(KIND_ICON_SIZE))),
                )
                .children(card.kind_label.map(single_line))
                .children(card.lines_added.filter(|&added| added > 0).map(|added| {
                    div()
                        .flex_none()
                        .text_color(rgb(ADDED_GREEN))
                        .child(format!("+{added}"))
                })),
        )
        .children(
            card.changes
                .into_iter()
                .enumerate()
                .map(|(index, change)| change_row(index, change, &open_file, cx)),
        )
        .when(card.more_changes > 0, |list| {
            list.child(
                div()
                    .px_1()
                    .text_xs()
                    .text_color(muted)
                    .child(format!("and {} more", card.more_changes)),
            )
        })
}

/// A page's row under the tabs (Settings, Git): a heading, then a row like a tab's, selected
/// while its page shows, with a close button on hover or while selected.
pub struct PageRow {
    /// Element id, debug selector and hover group of the row.
    pub id: &'static str,
    pub heading: &'static str,
    pub label: SharedString,
    pub icon: Icon,
    pub selected: bool,
    pub focused: bool,
    /// Items with something new, as a chip at the right (none at 0).
    pub count: usize,
}

/// The Settings row under the tabs.
pub fn settings_row(
    selected: bool,
    focused: bool,
    on_select: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let row = PageRow {
        id: "settings-row",
        heading: "Settings",
        label: "Settings".into(),
        icon: Icon::new(IconName::Settings),
        selected,
        focused,
        count: 0,
    };
    page_row(row, on_select, on_close, cx)
}

pub fn page_row(
    row: PageRow,
    on_select: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let PageRow {
        id,
        heading,
        label,
        icon,
        selected,
        focused,
        count,
    } = row;
    let theme = cx.theme();
    let (background, foreground, hovered) = row_colors(selected, cx);
    let heading = div()
        .flex()
        .items_end()
        .h(px(SECTION_HEADING_HEIGHT))
        .pl_3()
        .pb_1()
        .bg(crate::window_background::panel_background(
            theme.sidebar,
            cx,
        ))
        .text_xs()
        .text_color(theme.muted_foreground)
        .child(heading);
    let row = div()
        .id(id)
        .debug_selector(move || id.into())
        .group(id)
        .flex()
        .items_center()
        .gap_3()
        .h(px(TAB_ROW_HEIGHT))
        .pl_3()
        .pr_2()
        .bg(background)
        .text_color(foreground)
        .hover(|style| style.bg(hovered))
        .on_click(on_select)
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(ICON_TILE_SIZE))
                .rounded_md()
                .bg(theme.secondary)
                .child(icon.size(px(SESSION_ICON_SIZE))),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_sm()
                .child(label),
        )
        .when(count > 0, |row| row.child(new_count_chip(id, count, cx)))
        .child(
            div()
                .when(!selected, |buttons| {
                    buttons.invisible().group_hover(id, |style| style.visible())
                })
                .child(
                    Button::new(SharedString::from(format!("close-{id}")))
                        .icon(IconName::Close)
                        .ghost()
                        .xsmall()
                        .tooltip(shortcuts::with_shortcut("Close", &CloseTab, cx))
                        .on_click(on_close),
                ),
        )
        .when(focused, |row| row.child(focus_ring(theme.ring)));
    div().flex().flex_col().child(heading).child(row)
}

/// Shown when the sidebar search matches no tab.
pub fn no_matches_hint(cx: &App) -> impl IntoElement {
    div()
        .bg(crate::window_background::panel_background(
            cx.theme().sidebar,
            cx,
        ))
        .flex()
        .items_center()
        .h(px(HINT_ROW_HEIGHT))
        .pl_3()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child("No matching tabs.")
}

/// What a collapsed group shows about its tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GroupSummary {
    pub needs_attention: usize,
    pub working: usize,
    pub running: usize,
    pub ready_for_review: usize,
}

impl GroupSummary {
    pub fn of(statuses: impl IntoIterator<Item = TabStatus>) -> Self {
        let mut summary = Self::default();
        for status in statuses {
            match status {
                TabStatus::NeedsAttention => summary.needs_attention += 1,
                TabStatus::Working => summary.working += 1,
                TabStatus::Running => summary.running += 1,
                TabStatus::ReadyForReview => summary.ready_for_review += 1,
                _ => {}
            }
        }
        summary
    }

    /// (status, count) for each status present, most urgent first.
    fn chips(self) -> impl Iterator<Item = (TabStatus, usize)> {
        [
            (TabStatus::NeedsAttention, self.needs_attention),
            (TabStatus::Working, self.working),
            (TabStatus::Running, self.running),
            (TabStatus::ReadyForReview, self.ready_for_review),
        ]
        .into_iter()
        .filter(|(_, count)| *count > 0)
    }
}

pub fn group_card(
    name: SharedString,
    count: usize,
    summary: GroupSummary,
    cx: &App,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .w(px(GROUP_CARD_WIDTH))
        .text_sm()
        .text_color(cx.theme().foreground)
        .child(single_line(name))
        .child(format!(
            "{count} {}",
            if count == 1 { "tab" } else { "tabs" }
        ))
        .child(format!("Working: {}", summary.working))
        .child(format!("Waiting: {}", summary.needs_attention))
        .child(format!(
            "{}: {}",
            TabStatus::ReadyForReview.label(),
            summary.ready_for_review
        ))
}

/// What a sidebar row shows for one group.
pub struct GroupRow {
    /// Unique among the sidebar's group rows, for element ids.
    pub slot: usize,
    pub name: SharedString,
    pub color: Option<TabColor>,
    pub collapsed: bool,
    pub tab_count: usize,
    pub summary: GroupSummary,
    /// The group is collapsed and holds the selected tab.
    pub holds_selected: bool,
    /// Shown in place of the name while the group is being renamed.
    pub name_editor: Option<AnyElement>,
}

/// The hover card's status text: an exited tab's also gives a failed exit code.
fn chip_label(status: TabStatus) -> SharedString {
    match status {
        TabStatus::Exited(code) => exit_label(code).into(),
        _ => status.label().into(),
    }
}

fn status_mark(status: TabStatus, cx: &App) -> AnyElement {
    let color = status.color(cx);
    match status {
        TabStatus::NeedsAttention => Icon::new(IconName::TriangleAlert)
            .size(px(DETAIL_ICON_SIZE))
            .into_any_element(),
        TabStatus::ReadyForReview => Icon::new(IconName::Check)
            .size(px(DETAIL_ICON_SIZE))
            .into_any_element(),
        TabStatus::Exited(_) if status.failed_exit() => Icon::new(IconName::Close)
            .size(px(DETAIL_ICON_SIZE))
            .into_any_element(),
        // The same dot as the Working and Running badges on a tab icon (not pulsing here).
        _ => div()
            .size(px(STATUS_DOT_SIZE))
            .rounded_full()
            .bg(color)
            .into_any_element(),
    }
}

fn row_colors(selected: bool, cx: &App) -> (Hsla, Hsla, Hsla) {
    let theme = cx.theme();
    let background = crate::window_background::panel_background;
    if selected {
        return (
            background(theme.sidebar_accent, cx),
            theme.sidebar_accent_foreground,
            background(theme.sidebar_accent, cx),
        );
    }
    (
        background(theme.sidebar, cx),
        theme.sidebar_foreground,
        hover_background(cx),
    )
}

/// The dot of something new (a merge request's row): the Ready-for-review color, the size of
/// the status dots.
pub fn new_dot(cx: &App) -> Div {
    div()
        .flex_none()
        .size(px(STATUS_DOT_SIZE))
        .rounded_full()
        .bg(new_color(cx))
}

/// The color of things with something new: Ready for review's.
pub fn new_color(cx: &App) -> Hsla {
    TabStatus::ReadyForReview.color(cx)
}

/// A count of things with something new on element `id`, drawn like a group's
/// Ready-for-review chip; its debug selector is `<id>-count`.
pub fn new_count_chip(id: &'static str, count: usize, cx: &App) -> impl IntoElement {
    div()
        .flex_none()
        .debug_selector(move || format!("{id}-count"))
        .child(summary_chip(TabStatus::ReadyForReview, count, cx))
}

fn summary_chip(status: TabStatus, count: usize, cx: &App) -> impl IntoElement {
    let color = status.color(cx);
    div()
        .flex()
        .items_center()
        .gap_0p5()
        .text_xs()
        .text_color(color)
        .child(status_mark(status, cx))
        .child(count.to_string())
}

pub fn group_header(
    mut row: GroupRow,
    on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    menu: MenuBuilder,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    let group = SharedString::from(format!("group-{}", row.slot));
    let muted = theme.muted_foreground;
    let (background, hovered) = if row.holds_selected {
        let accent = crate::window_background::panel_background(theme.sidebar_accent, cx);
        (accent, accent)
    } else {
        (
            crate::window_background::panel_background(theme.sidebar, cx),
            hover_background(cx),
        )
    };
    let chevron = if row.collapsed {
        IconName::ChevronRight
    } else {
        IconName::ChevronDown
    };
    let count = match row.tab_count {
        1 => "1 tab".to_string(),
        count => format!("{count} tabs"),
    };
    let context_menu = menu.clone();
    let name = match row.name_editor.take() {
        Some(editor) => editor,
        None => div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_2()
            .child(single_line(row.name.clone()))
            .child(div().flex_none().text_xs().text_color(muted).child(count))
            .into_any_element(),
    };

    div()
        .id(("group", row.slot))
        .group(group.clone())
        .relative()
        .flex()
        .items_center()
        .gap_1()
        .h(px(GROUP_ROW_HEIGHT))
        .pl_2()
        .pr_2()
        .bg(background)
        .text_sm()
        .text_color(theme.sidebar_foreground)
        .hover(|style| style.bg(hovered))
        .on_click(on_toggle)
        .child(
            Icon::new(chevron)
                .size(px(GROUP_CHEVRON_SIZE))
                .text_color(muted),
        )
        .when_some(row.color, |header, color| {
            header.child(
                div()
                    .flex_none()
                    .size(px(GROUP_COLOR_SIZE))
                    .rounded_full()
                    .bg(tab_color(color)),
            )
        })
        .child(name)
        .when(row.collapsed, |header| {
            header.child(
                div().flex().items_center().gap_1p5().children(
                    row.summary
                        .chips()
                        .map(|(status, count)| summary_chip(status, count, cx)),
                ),
            )
        })
        .child(
            div()
                .invisible()
                .group_hover(group, |style| style.visible())
                .child(
                    Button::new(("group-menu", row.slot))
                        .icon(IconName::EllipsisVertical)
                        .ghost()
                        .xsmall()
                        .tooltip("Group menu")
                        .dropdown_menu(move |popup, window, cx| menu(popup, window, cx)),
                ),
        )
        .context_menu(move |popup, window, cx| context_menu(popup, window, cx))
}

/// Shown under an expanded group with no tabs.
pub fn empty_group_hint(cx: &App) -> impl IntoElement {
    div()
        .bg(crate::window_background::panel_background(
            cx.theme().sidebar,
            cx,
        ))
        .flex()
        .items_center()
        .h(px(HINT_ROW_HEIGHT))
        .pl_3()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child("No tabs. Drag one here.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use workspace_model::agents::{CLAUDE, COPILOT};

    #[gpui::test]
    fn row_backgrounds_follow_opacity_without_fading_text(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::settings_file::init_in_memory(cx);
            for percent in [30., 50., 100.] {
                crate::settings_file::preview(cx, |settings| {
                    settings.window_opacity = workspace_model::WindowOpacity::new(percent);
                });
                for selected in [false, true] {
                    let (normal, foreground, hovered) = row_colors(selected, cx);
                    assert_eq!(normal.a, percent as f32 / 100.);
                    assert_eq!(hovered.a, normal.a);
                    assert_eq!(foreground.a, 1.);
                    if selected {
                        assert_eq!(normal, hovered);
                    } else {
                        assert_ne!(normal, hovered);
                    }
                }
            }
        });
    }

    fn hex_of(color: Hsla) -> u32 {
        let rgba = gpui_kit::Rgba::from(color);
        let channel = |value: f32| (value * 255.).round() as u32;
        channel(rgba.r) << 16 | channel(rgba.g) << 8 | channel(rgba.b)
    }

    #[gpui::test]
    fn exit_badges_read_at_three_to_one_in_every_theme(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::component::{Theme, ThemeMode, ThemeRegistry};
        cx.update(|cx| {
            gpui_kit::init(cx);
            let check = |cx: &App| {
                let theme = cx.theme();
                for code in [Some(0), Some(3), None] {
                    let badge = hex_of(TabStatus::Exited(code).color(cx));
                    for background in [theme.sidebar, theme.sidebar_accent] {
                        let ratio = workspace_model::contrast_ratio(badge, hex_of(background));
                        assert!(ratio >= 3., "{} {code:?} {ratio}", theme.theme_name());
                    }
                }
                if theme.is_dark() {
                    assert_eq!(TabStatus::Exited(Some(3)).color(cx), theme.danger);
                }
            };
            Theme::change(ThemeMode::Dark, None, cx);
            check(cx);
            for palette in [&light_theme::SOFT_LIGHT, &light_theme::SEPIA] {
                let config =
                    light_theme::config(ThemeRegistry::global(cx).default_light_theme(), palette);
                Theme::global_mut(cx).light_theme = config.into();
                Theme::change(ThemeMode::Light, None, cx);
                check(cx);
            }
        });
    }

    #[test]
    fn the_hover_card_gives_a_failed_exit_code() {
        assert_eq!(chip_label(TabStatus::Exited(Some(0))), "Exited");
        assert_eq!(chip_label(TabStatus::Exited(Some(3))), "Exited (3)");
        assert_eq!(chip_label(TabStatus::Exited(None)), "Exited (no exit code)");
        assert_eq!(chip_label(TabStatus::Idle), "Idle");
    }

    #[test]
    fn a_tab_wants_the_user_when_it_turns_waiting_or_finishes_a_turn() {
        use TabStatus::*;
        assert!(NeedsAttention.wants_user_after(Working));
        assert!(NeedsAttention.wants_user_after(Idle));
        assert!(ReadyForReview.wants_user_after(Working));
        assert!(ReadyForReview.wants_user_after(Running));
        assert!(Idle.wants_user_after(Working));
        // No change, or a change the user caused or doesn't need to see.
        assert!(!NeedsAttention.wants_user_after(NeedsAttention));
        assert!(!Working.wants_user_after(NeedsAttention));
        assert!(!Idle.wants_user_after(ReadyForReview));
        assert!(!Idle.wants_user_after(NeedsAttention));
        assert!(!Exited(Some(0)).wants_user_after(Working));
        assert!(!Exited(Some(1)).wants_user_after(Exited(Some(0))));
        assert!(!Quiet.wants_user_after(Active));
    }

    #[test]
    fn running_badge_pulses_only_with_every_condition_including_the_switch() {
        assert_eq!(running_pulse(true, true), RunningPulse::Animated);
        for (may_animate, pulsing) in [(false, true), (true, false), (false, false)] {
            assert_eq!(running_pulse(may_animate, pulsing), RunningPulse::Still);
        }
    }

    #[test]
    fn a_working_copilot_or_renamed_claude_tab_shows_the_spinner_turning_when_allowed() {
        let copilot = SessionKind::Agent(COPILOT);
        let claude = SessionKind::Agent(CLAUDE);
        for (kind, title_hidden) in [(copilot, false), (copilot, true), (claude, true)] {
            assert_eq!(
                working_spinner(
                    kind,
                    TabStatus::Working,
                    title_hidden,
                    RunningPulse::Animated
                ),
                Some(RunningPulse::Animated)
            );
            assert_eq!(
                working_spinner(kind, TabStatus::Working, title_hidden, RunningPulse::Still),
                Some(RunningPulse::Still),
                "animations off or not allowed: a still spinner, no timer"
            );
            for status in [
                TabStatus::NeedsAttention,
                TabStatus::ReadyForReview,
                TabStatus::Idle,
                TabStatus::Running,
                TabStatus::Active,
                TabStatus::Quiet,
                TabStatus::Unavailable,
                TabStatus::Exited(Some(0)),
                TabStatus::Exited(None),
                TabStatus::Disconnected,
            ] {
                assert_eq!(
                    working_spinner(kind, status, title_hidden, RunningPulse::Animated),
                    None,
                    "{status:?}"
                );
            }
        }
        assert_eq!(
            working_spinner(claude, TabStatus::Working, false, RunningPulse::Animated),
            None,
            "Claude Code animates its own title"
        );
        for title_hidden in [false, true] {
            assert_eq!(
                working_spinner(
                    SessionKind::Shell,
                    TabStatus::Working,
                    title_hidden,
                    RunningPulse::Animated
                ),
                None
            );
        }
    }

    #[test]
    fn unread_completion_has_one_label_and_remains_an_attention_target() {
        assert_eq!(TabStatus::ReadyForReview.label(), "Ready for review");
        assert_eq!(TabStatus::ReadyForReview.attention(), Some(Attention::Done));
        assert_eq!(TabStatus::Idle.attention(), None);
    }

    #[test]
    fn summary_counts_the_statuses_worth_showing() {
        let summary = GroupSummary::of([
            TabStatus::Working,
            TabStatus::NeedsAttention,
            TabStatus::Working,
            TabStatus::Idle,
            TabStatus::Running,
            TabStatus::ReadyForReview,
            TabStatus::Quiet,
            TabStatus::Unavailable,
            TabStatus::Active,
        ]);
        assert_eq!(
            summary,
            GroupSummary {
                needs_attention: 1,
                working: 2,
                running: 1,
                ready_for_review: 1,
            }
        );
        let chips: Vec<_> = summary.chips().collect();
        assert_eq!(
            chips,
            vec![
                (TabStatus::NeedsAttention, 1),
                (TabStatus::Working, 2),
                (TabStatus::Running, 1),
                (TabStatus::ReadyForReview, 1),
            ]
        );
        assert_eq!(GroupSummary::of([TabStatus::Idle]).chips().count(), 0);
    }

    #[test]
    fn empty_groups_have_zero_totals() {
        assert_eq!(GroupSummary::of([]), GroupSummary::default());
    }
}
