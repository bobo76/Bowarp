//! The Merge Requests settings page: the page's switch, then the GitLab connection, with the
//! instance URL (`gitlab_url` in `settings.json`) and the personal access token, kept per URL
//! in the OS credential store (`gitlab_token`) and never shown back, and the Connection row
//! testing them (`gitlab_connection`).

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::setting::{SettingField, SettingGroup, SettingItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, AppContext, Axis, Context, Entity, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Subscription, Window, div,
};
use workspace_model::FeatureSwitch;
use workspace_model::gitlab::connection::{self, ResultLine, TestResult, Tone};
use workspace_model::gitlab::{self, TokenState};

use super::{SettingsField, switch_row, text_row};
use crate::{gitlab_connection, gitlab_token, settings_file};

const KEYWORDS: [&str; 6] = ["gitlab", "merge", "request", "server", "token", "review"];

pub fn merge_request_groups(cx: &App) -> Vec<SettingGroup> {
    vec![
        SettingGroup::new()
            .title("Merge Requests")
            .item(page_switch_row()),
        SettingGroup::new()
            .title("GitLab connection")
            .description("The GitLab server whose merge requests the app follows, and your access.")
            .items([url_row(), token_row(cx), connection_row()]),
    ]
}

/// The page's switch. Off leaves the connection below usable: Test is an explicit request.
fn page_switch_row() -> SettingItem {
    switch_row(
        "Merge Requests page",
        "Show the Merge Requests page (Ctrl+Shift+M, the title bar button). Off: the button is \
         hidden and the shortcut does nothing, and the page and its sidebar row close. The \
         connection below stays usable.",
        SettingsField::new(
            |settings| settings.merge_requests_page.is_on(),
            |settings, value| settings.merge_requests_page = FeatureSwitch::new(value),
        ),
    )
    .keywords(KEYWORDS)
}

fn url_row() -> SettingItem {
    text_row(
        "GitLab URL",
        "The GitLab server's address, self-hosted included. Saved with https:// when no scheme \
         is given, without trailing slashes or anything from /-/ or /api/v4 on. Empty: not \
         connected.",
        "https://gitlab.com",
        SettingsField::new(
            |settings| settings.gitlab_url.clone(),
            |settings, url| settings.gitlab_url = gitlab::normalize_instance_url(&url),
        ),
    )
    .keywords(KEYWORDS)
}

fn token_row(cx: &App) -> SettingItem {
    let url = &settings_file::settings(cx).gitlab_url;
    let state = gitlab_token::token_state(url, cx);
    let failure = gitlab_token::failure(url, cx);
    SettingItem::new(
        "Personal access token",
        SettingField::render(|_, window, cx| token_control(window, cx)),
    )
    .description(gitlab::token_description(url, &state, failure.as_deref()))
    .keywords(KEYWORDS)
}

/// The masked token field and, once a token is stored, its Remove button.
fn token_control(window: &mut Window, cx: &mut App) -> AnyElement {
    let url = settings_file::settings(cx).gitlab_url.clone();
    let state = gitlab_token::token_state(&url, cx);
    read_when_unread(&url, &state, cx);
    let input = token_input(&state, window, cx);
    let field = Input::new(&input)
        .small()
        .w_64()
        .mask_toggle()
        .disabled(!state.accepts_token(&url));
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(field)
        .when(state == TokenState::Stored, |row| {
            row.child(remove_button(url))
        })
        .into_any_element()
}

/// The first draw for a URL reads its token, after the frame (once per run, off the UI thread).
fn read_when_unread(url: &str, state: &TokenState, cx: &mut App) {
    if *state != TokenState::Unread {
        return;
    }
    let url = url.to_owned();
    cx.defer(move |cx| gitlab_token::read_once(&url, cx));
}

fn remove_button(url: String) -> Button {
    Button::new("gitlab-token-remove")
        .icon(IconName::Delete)
        .label("Remove token")
        .ghost()
        .xsmall()
        .on_click(move |_, _, cx| {
            gitlab_token::remove(&url, cx);
            gitlab_connection::forget(&url, cx);
        })
}

fn connection_row() -> SettingItem {
    SettingItem::new(
        "Connection",
        SettingField::render(|_, _, cx| connection_control(cx)),
    )
    .description("Asks the GitLab server who the stored token belongs to.")
    // Under the title: the result line can be long (an error, an expiry).
    .layout(Axis::Vertical)
    .keywords(KEYWORDS)
}

/// The last test's result line and the Test connection button, off while a test runs.
fn connection_control(cx: &mut App) -> AnyElement {
    let url = settings_file::settings(cx).gitlab_url.clone();
    let result = gitlab_connection::result(&url, cx);
    let line = connection::result_line(&result, &url);
    let button = Button::new("gitlab-test-connection")
        .icon(IconName::RefreshCw)
        .label("Test connection")
        .ghost()
        .xsmall()
        .disabled(result == TestResult::Testing)
        .on_click(move |_, _, cx| gitlab_connection::test(&url, cx));
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(result_text(line, cx))
        .child(
            div()
                .flex_none()
                .debug_selector(|| "gitlab-test-connection".into())
                .child(button),
        )
        .into_any_element()
}

/// An icon and the text (never color alone), cut to fit with the whole text in a tooltip.
fn result_text(line: ResultLine, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (icon, color) = match line.tone {
        Tone::Fine => (IconName::CircleCheck, theme.success),
        Tone::Neutral => (IconName::Info, theme.muted_foreground),
        Tone::Busy => (IconName::LoaderCircle, theme.muted_foreground),
        Tone::Problem => (IconName::TriangleAlert, theme.warning),
    };
    let text = div()
        .id("gitlab-connection-result")
        .debug_selector(|| "gitlab-connection-result".into())
        .min_w_0()
        .flex_shrink(1.)
        .flex()
        .items_center()
        .gap_2()
        .text_sm()
        .child(Icon::new(icon).small().text_color(color).flex_none())
        .child(div().min_w_0().truncate().child(line.text));
    text.when_some(line.details, |text, details| {
        text.tooltip(move |window, cx| Tooltip::new(details.clone()).build(window, cx))
    })
    .into_any_element()
}

/// The token field's input, kept across renders.
struct TokenField {
    input: Entity<InputState>,
    /// The input's placeholder, which says whether a token is stored.
    placeholder: &'static str,
    _events: Subscription,
}

fn token_input(state: &TokenState, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    let key = SharedString::from("gitlab-token-input");
    let field = window.use_keyed_state(key, cx, new_token_field);
    let input = field.read(cx).input.clone();
    let placeholder = state.placeholder();
    if field.read(cx).placeholder != placeholder {
        field.update(cx, |field, _| field.placeholder = placeholder);
        input.update(cx, |input, cx| {
            input.set_placeholder(placeholder, window, cx)
        });
    }
    input
}

/// Enter or leaving the field saves what was typed and empties it, and a save tests the
/// connection; so does removing the page, which drops this state before the input can deliver
/// Blur. Enter with nothing typed tests the stored token.
fn new_token_field(window: &mut Window, cx: &mut Context<TokenField>) -> TokenField {
    // Made when the page is shown (released when it is removed), so a failed read gets one new try.
    cx.defer(gitlab_token::retry_unavailable);
    let input = cx.new(|cx| InputState::new(window, cx).masked(true));
    cx.on_release(|field: &mut TokenField, cx| {
        save_typed(&field.input, cx);
    })
    .detach();
    let events = cx.subscribe_in(
        &input,
        window,
        |_, input, event: &InputEvent, window, cx| {
            let enter = matches!(event, InputEvent::PressEnter { .. });
            if !enter && !matches!(event, InputEvent::Blur) {
                return;
            }
            if save_typed(input, cx) {
                input.update(cx, |input, cx| input.set_value("", window, cx));
            } else if enter {
                test_current(cx);
            }
        },
    );
    TokenField {
        input,
        placeholder: "",
        _events: events,
    }
}

/// Test the current URL's stored token, unless no URL is set (the field is disabled then).
fn test_current(cx: &mut App) {
    let url = settings_file::settings(cx).gitlab_url.clone();
    if !url.is_empty() {
        gitlab_connection::test(&url, cx);
    }
}

/// Store the token typed in `input` for the current URL and test it once stored; whether
/// there was one to store.
fn save_typed(input: &Entity<InputState>, cx: &mut App) -> bool {
    let token = input.read(cx).value().trim().to_owned();
    let url = settings_file::settings(cx).gitlab_url.clone();
    if token.is_empty() || url.is_empty() {
        return false;
    }
    gitlab_token::save(&url, token, cx);
    gitlab_connection::test(&url, cx);
    true
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui_kit::component::Root;
    use gpui_kit::{
        FocusHandle, Focusable, InteractiveElement, Render, TestAppContext, VisualTestContext,
    };

    use super::*;

    const URL: &str = "https://gitlab.example.com";

    struct TokenPage {
        focus: FocusHandle,
        input: Option<Entity<InputState>>,
        /// Whether the token control is drawn, as the Merge Requests page shown.
        shown: bool,
    }

    impl Render for TokenPage {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            if !self.shown {
                return div().track_focus(&self.focus);
            }
            let control = token_control(window, cx);
            let key = SharedString::from("gitlab-token-input");
            let field: Entity<TokenField> =
                window.use_keyed_state(key, cx, |_, _| unreachable!("token_control made it"));
            self.input = Some(field.read(cx).input.clone());
            div()
                .track_focus(&self.focus)
                .child(control)
                .child(connection_control(cx))
        }
    }

    fn open_page(cx: &mut TestAppContext, url: &str) -> (Entity<TokenPage>, VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            settings_file::init_in_memory(cx);
            settings_file::update(cx, |settings| settings.gitlab_url = url.to_owned());
            let connected: gitlab_connection::Request =
                Arc::new(|_, token| TestResult::Connected(account(token)));
            cx.set_global(gitlab_connection::GitLabTests::with_request(connected));
        });
        let captured = std::cell::OnceCell::new();
        let window = cx.add_window(|window, cx| {
            let page = cx.new(|cx| {
                cx.observe_global::<gitlab_token::GitLabTokens>(|_, cx| cx.notify())
                    .detach();
                cx.observe_global::<gitlab_connection::GitLabTests>(|_, cx| cx.notify())
                    .detach();
                TokenPage {
                    focus: cx.focus_handle(),
                    input: None,
                    shown: true,
                }
            });
            captured.set(page.clone()).ok().unwrap();
            Root::new(page, window, cx)
        });
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        (captured.into_inner().unwrap(), cx)
    }

    fn input(cx: &mut VisualTestContext, page: &Entity<TokenPage>) -> Entity<InputState> {
        cx.update(|_, cx| page.read(cx).input.clone().unwrap())
    }

    fn focus_input(cx: &mut VisualTestContext, page: &Entity<TokenPage>) {
        let input = input(cx, page);
        cx.update(|window, cx| window.focus(&input.focus_handle(cx), cx));
        cx.run_until_parked();
    }

    fn state(cx: &mut VisualTestContext) -> TokenState {
        cx.update(|_, cx| gitlab_token::token_state(URL, cx))
    }

    /// The account the test request reports, named after the token it was sent.
    fn account(token: &str) -> connection::Account {
        connection::Account {
            name: "Ada".to_owned(),
            username: token.to_owned(),
            expires: None,
        }
    }

    fn tested(cx: &mut VisualTestContext) -> TestResult {
        cx.update(|_, cx| gitlab_connection::result(URL, cx))
    }

    #[gpui::test]
    fn enter_in_the_token_field_saves_then_tests_the_saved_token(cx: &mut TestAppContext) {
        let (page, mut cx) = open_page(cx, URL);
        assert_eq!(tested(&mut cx), TestResult::NotTested);
        focus_input(&mut cx, &page);
        cx.simulate_input("glpat-secret");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(
            tested(&mut cx),
            TestResult::Connected(account("glpat-secret"))
        );
    }

    #[gpui::test]
    fn enter_with_nothing_typed_tests_the_stored_token(cx: &mut TestAppContext) {
        let (page, mut cx) = open_page(cx, URL);
        cx.update(|_, cx| gitlab_token::save(URL, "glpat-old".to_owned(), cx));
        cx.run_until_parked();
        focus_input(&mut cx, &page);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(tested(&mut cx), TestResult::Connected(account("glpat-old")));
    }

    #[gpui::test]
    fn removing_the_token_goes_back_to_not_tested(cx: &mut TestAppContext) {
        let (page, mut cx) = open_page(cx, URL);
        focus_input(&mut cx, &page);
        cx.simulate_input("glpat-secret");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.update(|_, cx| {
            gitlab_token::remove(URL, cx);
            gitlab_connection::forget(URL, cx);
        });
        cx.run_until_parked();
        assert_eq!(tested(&mut cx), TestResult::NotTested);
        assert_eq!(state(&mut cx), TokenState::Missing);
    }

    #[gpui::test]
    fn the_test_button_tests_and_the_result_line_is_drawn(cx: &mut TestAppContext) {
        let (_page, mut cx) = open_page(cx, URL);
        // `debug_bounds` needs debug assertions: release test runs skip the drawn checks.
        if !cfg!(debug_assertions) {
            return;
        }
        assert!(cx.debug_bounds("gitlab-connection-result").is_some());
        let button = cx.debug_bounds("gitlab-test-connection").unwrap();
        cx.simulate_click(button.center(), Default::default());
        cx.run_until_parked();
        assert_eq!(tested(&mut cx), TestResult::NoToken);
    }

    #[gpui::test]
    fn drawing_the_field_reads_the_token_once(cx: &mut TestAppContext) {
        let (_page, mut cx) = open_page(cx, URL);
        assert_eq!(state(&mut cx), TokenState::Missing);
    }

    #[gpui::test]
    fn showing_the_page_again_reads_a_failed_read_once_more(cx: &mut TestAppContext) {
        let (page, mut cx) = open_page(cx, URL);
        let store = Arc::new(gitlab_token::tests::MemoryStore::failing("locked"));
        let shared: Arc<dyn gitlab_token::CredentialStore> = store.clone();
        let set_page = |cx: &mut VisualTestContext, shown: bool| {
            cx.update(|_, cx| {
                page.update(cx, |page, cx| {
                    page.shown = shown;
                    cx.notify();
                })
            });
            cx.run_until_parked();
        };
        set_page(&mut cx, false);
        cx.update(|_, cx| cx.set_global(gitlab_token::GitLabTokens::with_store(shared)));
        set_page(&mut cx, true);
        assert_eq!(state(&mut cx), TokenState::Unavailable("locked".into()));

        store.set_broken(None);
        set_page(&mut cx, false);
        set_page(&mut cx, true);
        assert_eq!(state(&mut cx), TokenState::Missing);
    }

    #[gpui::test]
    fn enter_saves_the_typed_token_and_empties_the_field(cx: &mut TestAppContext) {
        let (page, mut cx) = open_page(cx, URL);
        focus_input(&mut cx, &page);
        cx.simulate_input("glpat-secret");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(state(&mut cx), TokenState::Stored);
        let input = input(&mut cx, &page);
        cx.update(|window, cx| {
            assert_eq!(input.read(cx).value().as_ref(), "");
            assert!(
                input.focus_handle(cx).is_focused(window),
                "focus stays in the field"
            );
        });
    }

    #[gpui::test]
    fn leaving_the_field_saves_but_an_empty_field_never_removes(cx: &mut TestAppContext) {
        let (page, mut cx) = open_page(cx, URL);
        focus_input(&mut cx, &page);
        cx.simulate_input("  glpat-secret ");
        let outside = cx.update(|_, cx| page.read(cx).focus.clone());
        cx.update(|window, cx| window.focus(&outside, cx));
        cx.run_until_parked();
        assert_eq!(state(&mut cx), TokenState::Stored);

        focus_input(&mut cx, &page);
        cx.simulate_keystrokes("enter");
        cx.update(|window, cx| window.focus(&outside, cx));
        cx.run_until_parked();
        assert_eq!(state(&mut cx), TokenState::Stored);
    }

    #[gpui::test]
    fn removing_the_page_saves_the_typed_token(cx: &mut TestAppContext) {
        let (page, mut cx) = open_page(cx, URL);
        focus_input(&mut cx, &page);
        cx.simulate_input("glpat-secret");
        cx.update(|_, cx| {
            page.update(cx, |page, cx| {
                page.shown = false;
                cx.notify();
            })
        });
        cx.run_until_parked();
        assert_eq!(state(&mut cx), TokenState::Stored);
    }

    #[gpui::test]
    fn without_a_url_nothing_is_read_or_saved(cx: &mut TestAppContext) {
        let (page, mut cx) = open_page(cx, "");
        focus_input(&mut cx, &page);
        cx.simulate_input("glpat-secret");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(
            cx.update(|_, cx| gitlab_token::token_state("", cx)),
            TokenState::Unread
        );
    }
}
