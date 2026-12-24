//! The page's lists: "Mine" then "To review", each with its count, in one keyboard list, under the
//! banner of a failed refresh. In each section the merge requests are grouped under a muted header
//! per project (its path and count), not selectable. Each row starts with an "Open in browser"
//! button, which does what a click on the row does, then reads the merge request's title (a Draft
//! label in Mine) and its review state's label at the right, in To review with how many of the
//! user's threads are resolved ("3 of 5 resolved", muted), over its !iid, author (To review
//! only), its reviewers when "Show reviewers" is on ("Reviewers: you and 2", "you" in bold, named
//! on hover), who approved it ("Approved by you and 2", named on hover; not what its state says
//! already) and the age since its last update, recomputed on each render. A merge request with
//! something new has a green dot in the row's left padding, and its project header one after its
//! count, until it is opened or marked read; one with a reminder not seen has an alarm clock there
//! instead (the dot wins), on its header too when no row there has a dot. A snoozed or stopped row
//! says so at the end of its second line, muted.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, ClickEvent, ClipboardItem, Context, Div, FontWeight, HighlightStyle, Hsla,
    InteractiveElement, IntoElement, MouseButton, ParentElement, SharedString, Stateful,
    StatefulInteractiveElement, Styled, StyledText, Window, div, px,
};
use jiff::tz::TimeZone;
use workspace_model::gitlab::approvals::Approval;
use workspace_model::gitlab::merge_requests::{self, MergeRequest, Sections};
use workspace_model::gitlab::merge_status::MergeWords;
use workspace_model::gitlab::reminder_hold::ReminderHold;
use workspace_model::gitlab::resolved_threads::ResolvedThreads;
use workspace_model::gitlab::review_state::{Key, ReviewState, StateIcon};
use workspace_model::gitlab::reviewers::ReviewerWords;

use super::{MergeRequestsPage, agent_run, reminder_menu};
use crate::assets::{ALARM_CLOCK_ICON, CLOCK_ICON, MESSAGE_ICON, QUESTION_ICON, USERS_ICON};
use crate::merge_request_poller::{self, PollView};
use crate::{settings_file, sidebar, window_background};

const MINE: &str = "Mine";
const TO_REVIEW: &str = "To review";
const NO_MINE: &str = "No open merge request of yours";
const NOTHING_TO_REVIEW: &str = "Nothing to review";
/// The new dot's left edge from the title line's: centered in the row's 16 px left padding.
const NEW_DOT_INSET: f32 = -11.5;
/// The reminder clock's size, and its left edge from the title line's, centered like the dot.
const REMINDER_SIZE: f32 = 12.;
const REMINDER_INSET: f32 = -14.;

/// Where the merge request at `index` (in list order) is among the list's children: Mine's
/// header, its project headers and rows (or its empty line), then the same for To review.
pub(super) fn child_index(index: usize, sections: &Sections) -> usize {
    let mine = &sections.mine;
    if index < mine.len() {
        return 1 + index + merge_requests::groups_through(mine, index);
    }
    // An empty Mine still draws its muted line.
    let mine_children = (mine.len() + merge_requests::groups_through(mine, mine.len())).max(1);
    let at = index - mine.len();
    1 + mine_children + 1 + at + merge_requests::groups_through(&sections.to_review, at)
}

/// The time now in seconds since 1970, for the rows' ages and snoozes.
pub(super) fn now() -> i64 {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
}

/// One of the page's two sections.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Mine,
    ToReview,
}

impl Section {
    fn title(self) -> &'static str {
        match self {
            Self::Mine => MINE,
            Self::ToReview => TO_REVIEW,
        }
    }

    /// The muted line shown when the section has no merge request.
    fn empty_line(self) -> &'static str {
        match self {
            Self::Mine => NO_MINE,
            Self::ToReview => NOTHING_TO_REVIEW,
        }
    }
}

/// What the rows of one render share.
struct RowContext {
    now: i64,
    selected: Option<usize>,
    /// The merge requests with something new.
    new_keys: Arc<BTreeSet<Key>>,
    /// The merge requests with a reminder not seen.
    reminder_keys: Arc<BTreeSet<Key>>,
    /// The merge requests reminded for their state, and whether it is snoozed or stopped.
    holds: Arc<BTreeMap<Key, ReminderHold>>,
    /// The time zone a snooze's end shows in.
    zone: Option<TimeZone>,
    /// "Show reviewers": the rows say who the assigned reviewers are.
    show_reviewers: bool,
}

/// The mark in a row's left padding or after a project header's count.
/// Ordered by precedence: the dot wins over the clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Mark {
    /// Something new: the green dot.
    New,
    /// A reminder not seen: the alarm clock.
    Reminder,
}

impl Mark {
    /// The name in the mark's debug selector.
    fn name(self) -> &'static str {
        match self {
            Mark::New => "new",
            Mark::Reminder => "reminder",
        }
    }
}

impl RowContext {
    /// Merge request `key`'s mark: the dot wins over the clock.
    fn mark(&self, key: Key) -> Option<Mark> {
        if self.new_keys.contains(&key) {
            return Some(Mark::New);
        }
        self.reminder_keys.contains(&key).then_some(Mark::Reminder)
    }

    /// Where merge request `key`'s reminders stand now, when it was reminded for its state.
    fn hold(&self, key: Key) -> Option<ReminderHold> {
        self.holds.get(&key).map(|hold| hold.at(self.now))
    }

    /// The row's words for a snoozed or stopped merge request.
    fn hold_text(&self, hold: Option<ReminderHold>) -> Option<String> {
        hold?.text(self.zone.as_ref()?, self.now)
    }

    /// A project group's mark: a dot when a row has one, else a clock when a row has one.
    fn group_mark(&self, group: &[MergeRequest]) -> Option<Mark> {
        let marks = group
            .iter()
            .filter_map(|request| self.mark((request.project_id, request.iid)));
        marks.min()
    }
}

impl MergeRequestsPage {
    /// The banner (if a refresh failed), then the two sections.
    pub(super) fn lists(&self, view: &PollView, _: &mut Window, cx: &mut Context<Self>) -> Div {
        let sections = view.sections.clone();
        let rows = RowContext {
            now: now(),
            selected: self.selected.and_then(|key| sections.position(key)),
            new_keys: view.new_keys.clone(),
            reminder_keys: view.reminder_keys.clone(),
            holds: view.reminder_holds.clone(),
            zone: view.time_zone.clone(),
            show_reviewers: settings_file::settings(cx).gitlab_show_reviewers,
        };
        let mut list = div()
            .id("merge-requests-list")
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .pb_2();
        list = self.section(list, Section::Mine, &sections.mine, 0, &rows, cx);
        let offset = sections.mine.len();
        list = self.section(
            list,
            Section::ToReview,
            &sections.to_review,
            offset,
            &rows,
            cx,
        );
        let list = list.children(hidden_drafts(sections.hidden_drafts, cx));
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .children(self.banner(view, cx))
            .child(list)
    }

    /// The banner of a failed refresh: its lines and Retry.
    fn banner(&self, view: &PollView, cx: &App) -> Option<Div> {
        if view.banner.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let retry = self
            .retry_button("merge-requests-retry", view)
            .outline()
            .small();
        let banner = div()
            .debug_selector(|| "merge-requests-banner".into())
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .px_4()
            .py_2()
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.muted)
            .child(
                Icon::new(IconName::TriangleAlert)
                    .small()
                    .text_color(theme.warning),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .text_sm()
                    .children(view.banner.iter().map(|line| div().child(line.clone()))),
            )
            .child(
                div()
                    .debug_selector(|| "merge-requests-retry".into())
                    .child(retry),
            );
        Some(banner)
    }

    /// One section's header with its count, then its project groups, or its muted line when it
    /// has none.
    fn section(
        &self,
        list: gpui_kit::Stateful<Div>,
        section: Section,
        requests: &[MergeRequest],
        offset: usize,
        rows: &RowContext,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<Div> {
        let list = list.child(section_header(section.title(), requests.len(), cx));
        if requests.is_empty() {
            return list.child(muted_line(section.empty_line(), cx));
        }
        let mut list = list;
        let mut start = offset;
        for group in merge_requests::project_groups(requests) {
            list = list.child(project_header(
                start,
                &group[0].project_path,
                group.len(),
                rows.group_mark(group),
                cx,
            ));
            list = list.children(group.iter().enumerate().map(|(index, request)| {
                self.request_row(start + index, request, section, rows, cx)
            }));
            start += group.len();
        }
        list
    }

    fn request_row(
        &self,
        index: usize,
        request: &MergeRequest,
        section: Section,
        rows: &RowContext,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected = rows.selected == Some(index);
        let key = (request.project_id, request.iid);
        let mark = rows.mark(key);
        let hold = rows.hold(key);
        let hold_text = rows.hold_text(hold);
        let snooze_menu = self.snooze_menu_at(key);
        let page = cx.entity().downgrade();
        let url: SharedString = request.web_url.clone().into();
        let menu_url = url.clone();
        let updated = request.updated;
        let open_row = Rc::new(cx.listener(move |page, _: &ClickEvent, window, cx| {
            window.focus(&page.focus, cx);
            page.select(key, cx);
            super::open_request(&url, key, updated, cx);
        }));
        let open_button = open_button(index, open_row.clone(), cx);
        let theme = cx.theme();
        let selected_background = window_background::panel_background(theme.sidebar_accent, cx);
        let hovered = sidebar::hover_background(cx);
        div()
            .id(("merge-request", index))
            .debug_selector(move || format!("merge-request-{index}"))
            .flex()
            .flex_col()
            .w_full()
            .px_4()
            .py_1()
            .when(selected, |row| row.bg(selected_background))
            .when(!selected, |row| row.hover(|style| style.bg(hovered)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |page, _, window, cx| {
                    // A press on the row's button doesn't focus the page by itself.
                    window.focus(&page.focus, cx);
                    page.select(key, cx);
                }),
            )
            .on_click(move |event, window, cx| open_row(event, window, cx))
            .child(
                title_line(index, request, section, open_button, cx)
                    .children(mark.map(|mark| row_mark(index, mark, cx))),
            )
            .child(
                detail_line(index, request, section, rows, cx)
                    .children(hold_text.map(|text| hold_words(index, text))),
            )
            .when(snooze_menu.is_some(), |row| row.relative())
            .children(snooze_menu)
            .context_menu(move |menu, window, cx| {
                let runs = agent_run::offers(key, cx)
                    .into_iter()
                    .map(|offer| agent_run::run_item(offer, page.clone()));
                let menu = request_menu(menu, &menu_url, key, updated, mark.is_some(), runs);
                match hold {
                    Some(hold) => reminder_menu::row_items(menu, key, hold, window, cx),
                    None => menu,
                }
            })
            .into_any_element()
    }

    fn select(&mut self, key: (u64, u64), cx: &mut Context<Self>) {
        if self.selected != Some(key) {
            self.selected = Some(key);
            cx.notify();
        }
    }
}

/// Right-click on a row: Open in browser (marking it read), Copy link, a "Run <prompt>" for each
/// prompt set for where it stands (`runs`), and Mark as read when it has something new or a
/// reminder not seen (`marked`).
fn request_menu(
    menu: PopupMenu,
    url: &SharedString,
    key: Key,
    updated: i64,
    marked: bool,
    runs: impl Iterator<Item = PopupMenuItem>,
) -> PopupMenu {
    let (opened, copied) = (url.clone(), url.clone());
    let mark_read = PopupMenuItem::new("Mark as read")
        .on_click(move |_, _, cx| merge_request_poller::mark_read(key, updated, cx));
    let menu = menu
        .item(
            PopupMenuItem::new("Open in browser")
                .on_click(move |_, _, cx| super::open_request(&opened, key, updated, cx)),
        )
        .item(PopupMenuItem::new("Copy link").on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(copied.to_string()));
        }));
    runs.fold(menu, PopupMenu::item)
        .when(marked, |menu| menu.item(mark_read))
}

/// A row's mark (`merge-request-new-<index>` or `merge-request-reminder-<index>`), in its left
/// padding, centered on the title line.
fn row_mark(index: usize, mark: Mark, cx: &App) -> Div {
    let name = mark.name();
    div()
        .debug_selector(move || format!("merge-request-{name}-{index}"))
        .absolute()
        .top_0()
        .bottom_0()
        .left(px(mark_inset(mark)))
        .flex()
        .items_center()
        .child(mark_element(mark, cx))
}

/// The mark's left edge from the title line's, so both center in the 16 px padding.
fn mark_inset(mark: Mark) -> f32 {
    match mark {
        Mark::New => NEW_DOT_INSET,
        Mark::Reminder => REMINDER_INSET,
    }
}

/// The green dot, or the alarm clock in the same color (a shape, not a second color).
fn mark_element(mark: Mark, cx: &App) -> AnyElement {
    match mark {
        Mark::New => sidebar::new_dot(cx).into_any_element(),
        Mark::Reminder => Icon::empty()
            .path(ALARM_CLOCK_ICON)
            .size(px(REMINDER_SIZE))
            .text_color(sidebar::new_color(cx))
            .into_any_element(),
    }
}

/// The "Open in browser" button's hover and pressed backgrounds: tints of the text color, over
/// whatever the row draws. Ghost's hover background is the hovered row's own color.
pub(super) fn open_button_tints(cx: &App) -> (Hsla, Hsla) {
    let foreground = cx.theme().foreground;
    (foreground.opacity(0.1), foreground.opacity(0.2))
}

/// The row's "Open in browser" button (`merge-request-open-<index>`): `open_row` runs once, the
/// click doesn't go on to the row. Not a Tab stop, or Tab would stop on every row.
fn open_button(
    index: usize,
    open_row: Rc<impl Fn(&ClickEvent, &mut Window, &mut App) + 'static>,
    cx: &App,
) -> Button {
    let (hover, pressed) = open_button_tints(cx);
    let style = ButtonCustomVariant::new(cx)
        .foreground(cx.theme().secondary_foreground)
        .hover(hover)
        .active(pressed);
    Button::new(("merge-request-open", index))
        .debug_selector(move || format!("merge-request-open-{index}"))
        .icon(IconName::ExternalLink)
        .custom(style)
        .xsmall()
        .cursor_pointer()
        .tab_stop(false)
        .tooltip("Open in browser")
        .accessibility_label("Open in browser")
        .on_click(move |event, window, cx| {
            cx.stop_propagation();
            open_row(event, window, cx);
        })
}

/// The "Open in browser" button, the title, cut with an ellipsis, then in Mine a Draft's label,
/// and the review state's label with the user's resolved threads or what blocks the merge.
fn title_line(
    index: usize,
    request: &MergeRequest,
    section: Section,
    open_button: Button,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let draft_label = (request.draft && section == Section::Mine).then(|| {
        div()
            .flex_none()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child("Draft")
    });
    div()
        .relative()
        .flex()
        .items_center()
        .gap_2()
        .min_w_0()
        .child(open_button)
        .child(
            div()
                .debug_selector(move || format!("merge-request-title-{index}"))
                .flex_1()
                .min_w_0()
                .truncate()
                .text_sm()
                .child(request.title.clone()),
        )
        .children(draft_label)
        .child(state_part(index, request, section, cx))
}

/// The review state's label, then, when the row says it, how many of the user's threads are
/// resolved or, in Mine, what blocks the merge: never cut, the title gives way.
fn state_part(index: usize, request: &MergeRequest, section: Section, cx: &App) -> Div {
    let resolved = request
        .resolved_threads
        .map(|threads| resolved_words(index, threads, cx));
    let merge = request
        .merge
        .as_ref()
        .map(|merge| merge_words(index, merge, cx));
    div()
        .flex_none()
        .flex()
        .items_center()
        .child(state_label(index, request.review, section, cx))
        .children(resolved)
        .children(merge)
}

/// What blocks the merge, or that it is ready (`merge-request-merge-<index>`): accented when it
/// waits on the user, every known reason in its tooltip.
fn merge_words(index: usize, merge: &Arc<MergeWords>, cx: &App) -> Stateful<Div> {
    let tooltip = merge.tooltip.clone();
    div()
        .id(("merge-request-merge", index))
        .debug_selector(move || format!("merge-request-merge-{index}"))
        .flex_none()
        .text_xs()
        .text_color(label_color(merge.accented, cx))
        .child(format!(" · {}", merge.text))
        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
}

/// A label's color in a row: accented when it waits on the user, else muted.
fn label_color(accented: bool, cx: &App) -> Hsla {
    if accented {
        return cx.theme().info;
    }
    cx.theme().muted_foreground
}

/// How many of the user's threads are resolved (`merge-request-resolved-<index>`), muted whatever
/// the state's color.
fn resolved_words(index: usize, threads: ResolvedThreads, cx: &App) -> Stateful<Div> {
    div()
        .id(("merge-request-resolved", index))
        .debug_selector(move || format!("merge-request-resolved-{index}"))
        .flex_none()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(format!(" · {}", threads.text()))
        .tooltip(move |window, cx| Tooltip::new(threads.tooltip()).build(window, cx))
}

/// The review state's icon and text, a plain label (a border or background would read as a
/// button): accented when it waits on the user, else muted.
fn state_label(index: usize, state: ReviewState, section: Section, cx: &App) -> Div {
    let accented = match section {
        Section::Mine => state.accented_in_mine(),
        Section::ToReview => state.accented_in_to_review(),
    };
    let color = label_color(accented, cx);
    div()
        .debug_selector(move || format!("merge-request-state-{index}"))
        .flex_none()
        .flex()
        .items_center()
        .gap_1()
        .text_xs()
        .text_color(color)
        .child(state_icon(state.icon()).xsmall().text_color(color))
        .child(state.text())
}

fn state_icon(icon: StateIcon) -> Icon {
    match icon {
        StateIcon::Threads => Icon::empty().path(MESSAGE_ICON),
        StateIcon::Eye => Icon::new(IconName::Eye),
        StateIcon::Recheck => Icon::new(IconName::RotateCw),
        StateIcon::Clock => Icon::empty().path(CLOCK_ICON),
        StateIcon::Check => Icon::new(IconName::CircleCheck),
        StateIcon::Users => Icon::empty().path(USERS_ICON),
        StateIcon::Unknown => Icon::empty().path(QUESTION_ICON),
    }
}

/// A snoozed or stopped row's words (`merge-request-hold-<index>`), after its age.
fn hold_words(index: usize, text: String) -> Div {
    div()
        .debug_selector(move || format!("merge-request-hold-{index}"))
        .flex_none()
        .child(format!(" · {text}"))
}

/// The !iid and the author (To review only), the reviewers when shown, who approved it with
/// their names as its tooltip, then the age since the last update with the created and updated
/// dates as its tooltip. It starts under the title, not under the button.
fn detail_line(
    index: usize,
    request: &MergeRequest,
    section: Section,
    rows: &RowContext,
    cx: &App,
) -> Div {
    let reviewers = request
        .reviewer_words
        .as_ref()
        .filter(|_| rows.show_reviewers);
    let identity = identity_words(index, request, section);
    let dates = merge_requests::dates_tooltip(request);
    div()
        .flex()
        .min_w_0()
        // The title line's button (`size_5`) and gap (`gap_2`).
        .pl_7()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(match reviewers {
            Some(reviewers) => with_reviewers(index, identity, reviewers),
            None => identity,
        })
        .children(
            request
                .approval
                .as_ref()
                .map(|approval| approval_words(index, approval)),
        )
        .child(
            div()
                .id(("merge-request-age", index))
                .debug_selector(move || format!("merge-request-age-{index}"))
                .flex_none()
                .child(format!(
                    " · {}",
                    merge_requests::updated_age(request, rows.now)
                ))
                .tooltip(move |window, cx| Tooltip::new(dates.clone()).build(window, cx)),
        )
}

/// The !iid and the author (To review only), cut with an ellipsis.
fn identity_words(index: usize, request: &MergeRequest, section: Section) -> Div {
    let mut parts = vec![format!("!{}", request.iid)];
    if section == Section::ToReview {
        parts.push(request.author.clone());
    }
    div()
        .debug_selector(move || format!("merge-request-detail-{index}"))
        .min_w_0()
        .truncate()
        .child(parts.join(" · "))
}

/// `identity` then the reviewers, which give way first in a narrow window: `identity` is cut
/// only once they have no room left.
fn with_reviewers(index: usize, identity: Div, reviewers: &ReviewerWords) -> Div {
    div()
        .flex()
        .min_w_0()
        .child(identity.flex_none().max_w_full())
        .child(reviewers_part(index, reviewers))
}

/// Who the reviewers are (`merge-request-reviewers-<index>`), "you" in bold, all named in its
/// tooltip.
fn reviewers_part(index: usize, reviewers: &ReviewerWords) -> Stateful<Div> {
    const SEPARATOR: &str = " · ";
    let bold = HighlightStyle {
        font_weight: Some(FontWeight::BOLD),
        ..HighlightStyle::default()
    };
    let you = reviewers.you.clone();
    let you = you.map(|you| SEPARATOR.len() + you.start..SEPARATOR.len() + you.end);
    let text = StyledText::new(format!("{SEPARATOR}{}", reviewers.text))
        .with_highlights(you.map(|you| (you, bold)));
    let names = reviewers.tooltip.clone();
    div()
        .id(("merge-request-reviewers", index))
        .debug_selector(move || format!("merge-request-reviewers-{index}"))
        .min_w_0()
        .truncate()
        .child(text)
        .tooltip(move |window, cx| Tooltip::new(names.clone()).build(window, cx))
}

/// Who approved the merge request (`merge-request-approval-<index>`), named in its tooltip.
fn approval_words(index: usize, approval: &Arc<Approval>) -> Stateful<Div> {
    let names = approval.tooltip.clone();
    div()
        .id(("merge-request-approval", index))
        .debug_selector(move || format!("merge-request-approval-{index}"))
        .flex_none()
        .child(format!(" · {}", approval.text))
        .tooltip(move |window, cx| Tooltip::new(names.clone()).build(window, cx))
}

fn section_header(title: &'static str, count: usize, cx: &App) -> Div {
    div()
        .flex()
        .gap_2()
        .px_4()
        .pt_3()
        .pb_1()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(
            div()
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(count.to_string())
}

/// A project's header in a section, above its first row (`first`, in list order): its path,
/// then its count, quieter than the section header, and its rows' mark (`Mark`): a dot when a
/// row has one, else a clock when a row has one.
fn project_header(first: usize, path: &str, count: usize, mark: Option<Mark>, cx: &App) -> Div {
    let dot = mark.map(|mark| {
        let name = mark.name();
        div()
            .debug_selector(move || format!("merge-request-group-{name}-{first}"))
            .flex()
            .items_center()
            .child(mark_element(mark, cx))
    });
    div()
        .debug_selector(move || format!("merge-request-group-{first}"))
        .flex()
        .gap_2()
        .min_w_0()
        .px_4()
        .pt_2()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(div().min_w_0().truncate().child(path.to_owned()))
        .child(div().flex_none().child(count.to_string()))
        .children(dot)
}

fn muted_line(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .px_4()
        .py_1()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

/// The count of others' Drafts hidden from To review, if any.
fn hidden_drafts(count: usize, cx: &App) -> Option<Div> {
    let text = match count {
        0 => return None,
        1 => "1 Draft by others hidden".to_owned(),
        _ => format!("{count} Drafts by others hidden"),
    };
    Some(muted_line(text, cx).debug_selector(|| "merge-requests-hidden-drafts".into()))
}
