//! The Merge Requests page, shown in place of the selected tab like the Git page. Until it is
//! connected with projects subscribed it shows one of its states
//! (`workspace_model::gitlab::page`): not connected, with "Open GitLab settings"; nothing
//! subscribed, with "Subscribe to projects". Then it lists the subscribed projects' open merge
//! requests in "Mine" and "To review" (`list`), read from the [`MergeRequestPoller`],
//! under a header with "Updated HH:MM", Refresh (R) and "Projects" (P, the project picker,
//! `project_picker`); a failed refresh keeps the lists under a banner with Retry. The page
//! makes no network call itself; polling starts at launch. Opening a merge request (click,
//! Enter, "Open in browser") marks it read for the alerts (`merge_request_poller::mark_read`).
//! A reminded row can be snoozed or stopped (`reminder_menu`, keys S and X); a row with a prompt
//! set for where it stands can start an agent on it (`agent_run`, key A).

use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable};
use gpui_kit::{
    App, Context, Div, EventEmitter, FocusHandle, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, ScrollHandle, Styled, Subscription, Task, Window, div, px,
};
use workspace_model::gitlab::agent_prompt::AgentRun;
use workspace_model::gitlab::merge_requests::{self, Move};
use workspace_model::gitlab::page::{self, PageState};

use crate::assets::PULL_REQUEST_ICON;
use crate::gitlab_token::{self, GitLabTokens};
use crate::merge_request_poller::{self, MergeRequestPoller, PollView};
use crate::project_picker;
use crate::settings_file::{self, AppSettings};

pub(crate) mod agent_run;
mod list;
mod reminder_menu;
#[cfg(test)]
mod tests;

/// The message's column never gets wider than this, so the lines stay readable.
const COLUMN_WIDTH: f32 = 420.;
/// The icon above the message.
const ICON_SIZE: f32 = 32.;
/// How often the shown page draws its ages and snoozes again.
const CLOCK_TICK: Duration = Duration::from_secs(60);
/// The message when the first poll failed.
const NOT_LISTED: &str = "Merge requests couldn't be listed";

/// What the page asks of the workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergeRequestsPageEvent {
    /// "Open GitLab settings": Settings on its Merge Requests page.
    OpenSettings,
    /// "Run <prompt>" or A: open a new tab running the agent on the prompt.
    RunAgent(AgentRun),
}

pub struct MergeRequestsPage {
    focus: FocusHandle,
    /// The Retry button's (the banner's or the first failed poll's, never both).
    retry_focus: FocusHandle,
    /// Whether the page shows: it reads the token and redraws on changes only then.
    shown: bool,
    /// The selected merge request, by project id and !iid: it survives a refresh.
    selected: Option<(u64, u64)>,
    scroll: ScrollHandle,
    /// The Snooze menu S opened, while it shows.
    snooze_menu: Option<reminder_menu::SnoozeMenu>,
    /// Draws the page again each [`CLOCK_TICK`] while it shows: the workspace shows it cached,
    /// and the rows' ages come from the clock.
    clock: Option<Task<()>>,
    _tokens: Subscription,
    _settings: Subscription,
    _poller: Subscription,
    /// How many times the page was rendered, for the tests of its caching.
    #[cfg(test)]
    renders: usize,
}

impl EventEmitter<MergeRequestsPageEvent> for MergeRequestsPage {}

impl MergeRequestsPage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        // A token read, saved or removed (from Settings, or the read the page started).
        let tokens = cx.observe_global::<GitLabTokens>(|page, cx| {
            if page.shown {
                cx.notify();
            }
        });
        // The URL changed: its token is read, and the message follows.
        let settings = cx.observe_global::<AppSettings>(|page, cx| {
            if page.shown {
                page.read_token(cx);
                cx.notify();
            }
        });
        // A poll ended or started, or the busy state ended.
        let poller = cx.observe_global::<MergeRequestPoller>(|page, cx| {
            if page.shown {
                cx.notify();
            }
        });
        Self {
            focus: cx.focus_handle(),
            retry_focus: cx.focus_handle(),
            shown: false,
            selected: None,
            scroll: ScrollHandle::new(),
            snooze_menu: None,
            clock: None,
            _tokens: tokens,
            _settings: settings,
            _poller: poller,
            #[cfg(test)]
            renders: 0,
        }
    }

    #[cfg(test)]
    pub(crate) fn renders(&self) -> usize {
        self.renders
    }

    #[cfg(test)]
    pub(crate) fn selected(&self) -> Option<(u64, u64)> {
        self.selected
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    /// The page shows: read the URL's token unless this run did (a failed read is tried
    /// again).
    pub fn show(&mut self, cx: &mut Context<Self>) {
        self.shown = true;
        gitlab_token::retry_unavailable(cx);
        self.read_token(cx);
        self.clock = Some(Self::run_clock(cx));
        cx.notify();
    }

    fn run_clock(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(CLOCK_TICK).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        })
    }

    /// Select merge request `key` and scroll to it (an alert's toast clicked); nothing when
    /// it left the list.
    pub fn reveal(&mut self, key: (u64, u64), cx: &mut Context<Self>) {
        let sections = merge_request_poller::view(cx).sections;
        let Some(index) = sections.position(key) else {
            return;
        };
        self.selected = Some(key);
        self.scroll
            .scroll_to_item(list::child_index(index, &sections));
        cx.notify();
    }

    pub fn hide(&mut self) {
        self.shown = false;
        self.clock = None;
        self.snooze_menu = None;
    }

    fn read_token(&self, cx: &mut App) {
        let url = settings_file::settings(cx).gitlab_url.clone();
        gitlab_token::read_once(&url, cx);
    }

    fn state(cx: &App) -> (PageState, String) {
        let settings = settings_file::settings(cx);
        let url = settings.gitlab_url.clone();
        let subscribed = settings.gitlab_subscriptions.projects(&url).len();
        let token = gitlab_token::token_state(&url, cx);
        (page::page_state(&url, &token, subscribed), url)
    }

    /// Enter presses the message's button; P opens the project picker once connected; with
    /// projects subscribed, R refreshes, M marks the selection read, S snoozes its reminders,
    /// X stops them (or resumes a stop), A runs its agent prompt, and the list takes the other
    /// keys. A focused Retry leaves them to the page, but Enter.
    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let on_retry = keystroke.key != "enter" && self.retry_focus.is_focused(window);
        let on_page = self.focus.is_focused(window) || on_retry;
        if !on_page || keystroke.modifiers.modified() {
            return;
        }
        let state = Self::state(cx).0;
        let handled = match keystroke.key.as_str() {
            "enter" if matches!(state, PageState::NotConnected(_)) => {
                cx.emit(MergeRequestsPageEvent::OpenSettings);
                true
            }
            "enter" if state == PageState::NothingSubscribed => {
                project_picker::open(window, cx);
                true
            }
            "p" if state.connected() => {
                project_picker::open(window, cx);
                true
            }
            "r" if matches!(state, PageState::Subscribed(_)) => {
                merge_request_poller::refresh(cx);
                true
            }
            "m" if matches!(state, PageState::Subscribed(_)) => {
                self.mark_selected_read(cx);
                true
            }
            "s" if matches!(state, PageState::Subscribed(_)) => {
                self.open_snooze_menu(window, cx);
                true
            }
            "x" if matches!(state, PageState::Subscribed(_)) => {
                self.toggle_stop(window, cx);
                true
            }
            "a" if matches!(state, PageState::Subscribed(_)) => {
                self.run_selected(window, cx);
                true
            }
            key if matches!(state, PageState::Subscribed(_)) => self.list_key(key, cx),
            _ => false,
        };
        if handled {
            cx.stop_propagation();
        }
    }

    /// Arrows, Home, End, PageUp and PageDown move the selection; Enter opens it.
    fn list_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let step = match key {
            "up" => Move::Up,
            "down" => Move::Down,
            "home" => Move::Home,
            "end" => Move::End,
            "pageup" => Move::PageUp,
            "pagedown" => Move::PageDown,
            "enter" => return self.open_selected(cx),
            _ => return false,
        };
        self.step_selection(step, cx);
        true
    }

    fn step_selection(&mut self, step: Move, cx: &mut Context<Self>) {
        let sections = merge_request_poller::view(cx).sections;
        let current = self.selected.and_then(|key| sections.position(key));
        let Some(next) = merge_requests::step(current, step, sections.len()) else {
            return;
        };
        let request = &sections.get(next).expect("within the list");
        self.selected = Some((request.project_id, request.iid));
        self.scroll
            .scroll_to_item(list::child_index(next, &sections));
        cx.notify();
    }

    /// Mark the selected merge request read without opening it; nothing unless it is new or
    /// has a reminder not seen.
    fn mark_selected_read(&self, cx: &mut App) {
        let view = merge_request_poller::view(cx);
        let Some(index) = self.selected.and_then(|key| view.sections.position(key)) else {
            return;
        };
        let request = view.sections.get(index).expect("found");
        let key = (request.project_id, request.iid);
        if view.new_keys.contains(&key) || view.reminder_keys.contains(&key) {
            merge_request_poller::mark_read(key, request.updated, cx);
        }
    }

    /// Open the selected merge request in the browser; whether one is selected.
    fn open_selected(&self, cx: &mut App) -> bool {
        let sections = merge_request_poller::view(cx).sections;
        let Some(index) = self.selected.and_then(|key| sections.position(key)) else {
            return false;
        };
        let request = sections.get(index).expect("found");
        let key = (request.project_id, request.iid);
        open_request(&request.web_url, key, request.updated, cx);
        true
    }

    /// The message's button: none while the token is read or the first poll runs.
    fn button(state: &PageState, cx: &mut Context<Self>) -> Option<Button> {
        match state {
            PageState::NotConnected(_) => Some(
                Button::new("merge-requests-open-settings")
                    .label("Open GitLab settings")
                    .primary()
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(MergeRequestsPageEvent::OpenSettings);
                    })),
            ),
            PageState::ReadingToken | PageState::Subscribed(_) => None,
            PageState::NothingSubscribed => Some(
                Button::new("merge-requests-subscribe")
                    .label("Subscribe to projects")
                    .primary()
                    .on_click(|_, window, cx| project_picker::open(window, cx)),
            ),
        }
    }

    /// The header once projects are subscribed: the title, "Updated HH:MM", Refresh and
    /// "Projects".
    fn header(state: &PageState, view: &PollView, cx: &App) -> Option<Div> {
        if !matches!(state, PageState::Subscribed(_)) {
            return None;
        }
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .px_4()
            .py_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .flex_1()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Merge Requests"),
            )
            .children(Self::updated(view, cx))
            .child(Self::refresh_button(view))
            .child(Self::projects_button());
        Some(header)
    }

    fn updated(view: &PollView, cx: &App) -> Option<Div> {
        let time = view.updated.as_ref()?;
        let text = div()
            .debug_selector(|| "merge-requests-updated".into())
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(format!("Updated {time}"));
        Some(text)
    }

    fn refresh_button(view: &PollView) -> Div {
        let button = Button::new("merge-requests-refresh")
            .icon(IconName::RefreshCw)
            .ghost()
            .small()
            .loading(view.refreshing)
            .tooltip("Refresh (R)")
            .on_click(|_, _, cx| merge_request_poller::refresh(cx));
        div()
            .debug_selector(|| "merge-requests-refresh".into())
            .child(button)
    }

    fn projects_button() -> Div {
        let projects = Button::new("merge-requests-projects")
            .icon(IconName::Settings2)
            .label("Projects")
            .ghost()
            .small()
            .tooltip("Subscribed projects (P)")
            .on_click(|_, window, cx| project_picker::open(window, cx));
        div()
            .debug_selector(|| "merge-requests-projects".into())
            .child(projects)
    }
}

impl Render for MergeRequestsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.renders += 1;
        }
        let (state, url) = Self::state(cx);
        let view = merge_request_poller::view(cx);
        let header = Self::header(&state, &view, cx);
        let listed = matches!(state, PageState::Subscribed(_)) && view.listed;
        self.drop_unshown_snooze_menu(listed, &view.sections, window, cx);
        let retry_shown = matches!(state, PageState::Subscribed(_)) && !view.banner.is_empty();
        self.take_focus_from_gone_retry(retry_shown, window, cx);
        let body = match &state {
            PageState::Subscribed(_) if view.listed => self.lists(&view, window, cx),
            PageState::Subscribed(_) if !view.banner.is_empty() => self.not_listed(&view, cx),
            _ => Self::message(&state, &url, cx),
        };
        div()
            .id("merge-requests-page")
            .debug_selector(|| "merge-requests-page".into())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .children(header)
            .child(body)
    }
}

impl MergeRequestsPage {
    /// The centered icon, message and button, filling the page under the header.
    fn message(state: &PageState, url: &str, cx: &mut Context<Self>) -> Div {
        let button = Self::button(state, cx);
        let detail = state.detail(url);
        Self::centered(state.title(), detail, button, cx)
    }

    /// The first poll failed: no list to keep, the error and Retry in the page's middle.
    fn not_listed(&self, view: &PollView, cx: &mut Context<Self>) -> Div {
        let retry = self
            .retry_button("merge-requests-retry-first", view)
            .primary();
        Self::centered(NOT_LISTED, Some(view.banner.join("\n")), Some(retry), cx)
    }

    /// Retry, busy while the refresh runs.
    fn retry_button(&self, id: &'static str, view: &PollView) -> Button {
        Button::new(id)
            .label("Retry")
            .loading(view.refreshing)
            .track_focus(&self.retry_focus)
            .on_click(|_, _, cx| merge_request_poller::refresh(cx))
    }

    /// A good refresh removed the focused Retry: the keyboard goes back to the page.
    fn take_focus_from_gone_retry(&self, retry_shown: bool, window: &mut Window, cx: &mut App) {
        if retry_shown || !self.retry_focus.is_focused(window) {
            return;
        }
        let focus = self.focus.clone();
        window.defer(cx, move |window, cx| window.focus(&focus, cx));
    }

    fn centered(
        title: &'static str,
        detail: Option<String>,
        button: Option<Button>,
        cx: &App,
    ) -> Div {
        let theme = cx.theme();
        let detail = detail.map(|detail| {
            div()
                .text_sm()
                .text_center()
                .text_color(theme.muted_foreground)
                .child(detail)
        });
        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px_4()
            .gap_3()
            .child(
                Icon::empty()
                    .path(PULL_REQUEST_ICON)
                    .size(px(ICON_SIZE))
                    .text_color(theme.muted_foreground),
            )
            .child(
                div()
                    .debug_selector(|| "merge-requests-message".into())
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_1()
                    .max_w(px(COLUMN_WIDTH))
                    .child(div().text_lg().text_color(theme.foreground).child(title))
                    .children(detail),
            )
            .children(button.map(|button| {
                div()
                    .debug_selector(|| "merge-requests-button".into())
                    .child(button.small())
            }))
    }
}

/// Open a merge request (`key`, at `url`, last updated at `updated`) in the browser and mark
/// it read.
fn open_request(url: &str, key: (u64, u64), updated: i64, cx: &mut App) {
    open_in_browser(url, cx);
    merge_request_poller::mark_read(key, updated, cx);
}

/// Open a merge request's page in the browser, only if it is a web link (a server could send
/// a path to a program, which the system would run).
fn open_in_browser(url: &str, cx: &App) {
    if merge_requests::is_web_link(url) {
        cx.open_url(url);
    }
}
