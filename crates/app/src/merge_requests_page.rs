//! The Merge Requests page, shown in place of the selected tab like the Git page. For now it
//! shows only its empty states (`workspace_model::gitlab::page`): not connected, with "Open
//! GitLab settings", or nothing subscribed. It reads only what this run knows, the URL from the
//! settings and the token's state from [`GitLabTokens`], and makes no network call. The token is
//! read (off the UI thread, once per run) when the page first shows, since reading it may raise
//! the Linux keyring's unlock prompt.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable};
use gpui_kit::{
    App, Context, EventEmitter, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Render, Styled, Subscription, Window, div, px,
};
use workspace_model::gitlab::page::{self, PageState};

use crate::assets::PULL_REQUEST_ICON;
use crate::gitlab_token::{self, GitLabTokens};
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
        let url = settings_file::settings(cx).gitlab_url.clone();
        let token = gitlab_token::token_state(&url, cx);
        (page::page_state(&url, &token), url)
    }

    /// Enter presses the message's button when it is enabled.
    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        if !self.focus.is_focused(window) || keystroke.modifiers.modified() {
            return;
        }
        if keystroke.key == "enter" && matches!(Self::state(cx).0, PageState::NotConnected(_)) {
            cx.emit(MergeRequestsPageEvent::OpenSettings);
            cx.stop_propagation();
        }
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
            PageState::ReadingToken => None,
            // Projects can't be subscribed yet.
            PageState::NothingSubscribed => Some(
                Button::new("merge-requests-subscribe")
                    .label("Subscribe to projects")
                    .outline()
                    .disabled(true),
            ),
        }
    }
}

impl Render for MergeRequestsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (state, url) = Self::state(cx);
        let button = Self::button(&state, cx);
        let theme = cx.theme();
        let detail = state.detail(&url).map(|detail| {
            div()
                .text_sm()
                .text_center()
                .text_color(theme.muted_foreground)
                .child(detail)
        });
        div()
            .id("merge-requests-page")
            .debug_selector(|| "merge-requests-page".into())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px_4()
            .gap_3()
            .bg(theme.background)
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
            .children(button.map(|button| button.small()))
    }
}
