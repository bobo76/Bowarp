//! The Merge Requests page, shown in place of the selected tab like the Git page. For now it
//! shows only its states (`workspace_model::gitlab::page`): not connected, with "Open GitLab
//! settings"; nothing subscribed, with "Subscribe to projects"; or the projects subscribed,
//! under a header whose "Projects" button (or P) opens the project picker
//! (`project_picker`). It reads only what this run knows, the URL and subscriptions from the
//! settings and the token's state from [`GitLabTokens`], and makes no network call itself. The
//! token is read (off the UI thread, once per run) when the page first shows, since reading it
//! may raise the Linux keyring's unlock prompt.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable};
use gpui_kit::{
    App, Context, Div, EventEmitter, FocusHandle, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, Styled, Subscription, Window, div, px,
};
use workspace_model::gitlab::page::{self, PageState};

use crate::assets::PULL_REQUEST_ICON;
use crate::gitlab_token::{self, GitLabTokens};
use crate::project_picker;
use crate::settings_file::{self, AppSettings};

/// The message's column never gets wider than this, so the lines stay readable.
const COLUMN_WIDTH: f32 = 420.;
/// The icon above the message.
const ICON_SIZE: f32 = 32.;

/// What the page asks of the workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeRequestsPageEvent {
    /// "Open GitLab settings": Settings on its Merge Requests page.
    OpenSettings,
}

pub struct MergeRequestsPage {
    focus: FocusHandle,
    /// Whether the page shows: it reads the token and redraws on changes only then.
    shown: bool,
    _tokens: Subscription,
    _settings: Subscription,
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
        Self {
            focus: cx.focus_handle(),
            shown: false,
            _tokens: tokens,
            _settings: settings,
        }
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    /// The page shows: read the URL's token unless this run did (a failed read is tried again).
    pub fn show(&mut self, cx: &mut Context<Self>) {
        self.shown = true;
        gitlab_token::retry_unavailable(cx);
        self.read_token(cx);
        cx.notify();
    }

    pub fn hide(&mut self) {
        self.shown = false;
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

    /// Enter presses the message's button; P opens the project picker once connected.
    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        if !self.focus.is_focused(window) || keystroke.modifiers.modified() {
            return;
        }
        let state = Self::state(cx).0;
        match keystroke.key.as_str() {
            "enter" if matches!(state, PageState::NotConnected(_)) => {
                cx.emit(MergeRequestsPageEvent::OpenSettings);
            }
            "enter" if state == PageState::NothingSubscribed => project_picker::open(window, cx),
            "p" if state.connected() => project_picker::open(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// The message's button: none while the token is read.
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

    /// The header once projects are subscribed: the title and the "Projects" button.
    fn header(state: &PageState, cx: &App) -> Option<Div> {
        if !matches!(state, PageState::Subscribed(_)) {
            return None;
        }
        let projects = Button::new("merge-requests-projects")
            .icon(IconName::Settings2)
            .label("Projects")
            .ghost()
            .small()
            .tooltip("Subscribed projects (P)")
            .on_click(|_, window, cx| project_picker::open(window, cx));
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .px_4()
            .py_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Merge Requests"),
            )
            .child(
                div()
                    .debug_selector(|| "merge-requests-projects".into())
                    .child(projects),
            );
        Some(header)
    }
}

impl Render for MergeRequestsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (state, url) = Self::state(cx);
        let header = Self::header(&state, cx);
        let message = Self::message(&state, &url, cx);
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
            .child(message)
    }
}

impl MergeRequestsPage {
    /// The centered icon, message and button, filling the page under the header.
    fn message(state: &PageState, url: &str, cx: &mut Context<Self>) -> Div {
        let button = Self::button(state, cx);
        let theme = cx.theme();
        let detail = state.detail(url).map(|detail| {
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
                    .child(
                        div()
                            .text_lg()
                            .text_color(theme.foreground)
                            .child(state.title()),
                    )
                    .children(detail),
            )
            .children(button.map(|button| {
                div()
                    .debug_selector(|| "merge-requests-button".into())
                    .child(button.small())
            }))
    }
}
