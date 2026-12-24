//! The Merge Requests settings page: the page's switch, then the GitLab connection, with the
//! instance URL (`gitlab_url` in `settings.json`) and the personal access token, kept per URL
//! in the OS credential store (`gitlab_token`) and never shown back, and the Connection row
//! testing them (`gitlab_connection`), then the URL's subscribed projects with "Add projects…"
//! opening the project picker (`project_picker`), then the Reviewers group, the Reminders group
//! and the Agent prompts group (`merge_requests_page`'s `agent_run`).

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
use workspace_model::gitlab::agent_prompt::PromptSlot;
use workspace_model::gitlab::connection::{self, ResultLine, TestResult, Tone};
use workspace_model::gitlab::merge_requests::CheckInterval;
use workspace_model::gitlab::projects::Project;
use workspace_model::gitlab::reminders::ReminderHours;
use workspace_model::gitlab::{self, TokenState};

use super::{
    ControlState, DropdownChoices, DropdownOption, SettingsField, SliderRange, dropdown_row,
    gated_slider_row, gated_switch_row, gated_text_row, switch_row, text_row,
};
use crate::{gitlab_connection, gitlab_token, merge_request_poller, project_picker, settings_file};

mod folder_field;

const KEYWORDS: [&str; 6] = ["gitlab", "merge", "request", "server", "token", "review"];
const PROJECT_KEYWORDS: [&str; 5] = ["gitlab", "merge", "project", "subscribe", "subscription"];
const CHECK_KEYWORDS: [&str; 6] = ["gitlab", "merge", "poll", "refresh", "interval", "minutes"];
const IGNORE_KEYWORDS: [&str; 7] = [
    "gitlab",
    "merge",
    "bot",
    "username",
    "notification",
    "alert",
    "reminder",
];
const REVIEWER_KEYWORDS: [&str; 5] = ["gitlab", "merge", "reviewer", "review", "assigned"];
const NOTIFY_KEYWORDS: [&str; 6] = [
    "gitlab",
    "merge",
    "reviewer",
    "notification",
    "toast",
    "alert",
];
const REMINDER_KEYWORDS: [&str; 6] = ["gitlab", "merge", "remind", "stuck", "review", "hours"];
const PROMPT_KEYWORDS: [&str; 6] = ["gitlab", "merge", "agent", "prompt", "claude", "copilot"];
const CHECKOUT_KEYWORDS: [&str; 6] = ["gitlab", "merge", "branch", "checkout", "fetch", "switch"];
/// The checkout switch's title, also named by the fork refusal (`AgentRun::checkout_refusal`).
const CHECKOUT_TITLE: &str = "Check out the merge request's branch first";
const CHECKOUT_DESCRIPTION: &str = "Before a run in a project's folder, fetch the merge request's \
    branch from origin and switch to it there, as the Git page's branch picker does. Refused while \
    the folder has uncommitted changes: nothing is stashed or discarded. Not for merge requests \
    from forks.";
const WORKTREE_KEYWORDS: [&str; 6] = [
    "gitlab", "merge", "branch", "worktree", "folder", "separate",
];
const WORKTREE_TITLE: &str = "Run in a separate worktree";
/// "Remind after" and "Remind again every": whole hours, 1 to a week.
const REMINDER_SLIDER: SliderRange = SliderRange {
    min: ReminderHours::MIN as f32,
    max: ReminderHours::MAX as f32,
    step: 1.,
    unit: " h",
};
/// "Check every": whole minutes, 1 to 60.
const CHECK_SLIDER: SliderRange = SliderRange {
    min: CheckInterval::MIN as f32,
    max: CheckInterval::MAX as f32,
    step: 1.,
    unit: " min",
};

pub fn merge_request_groups(cx: &App) -> Vec<SettingGroup> {
    vec![
        SettingGroup::new()
            .title("Merge Requests")
            .item(page_switch_row()),
        SettingGroup::new()
            .title("GitLab connection")
            .description("The GitLab server whose merge requests the app follows, and your access.")
            .items([url_row(), token_row(cx), connection_row()]),
        subscriptions_group(cx),
        reviewers_group(),
        reminders_group(),
        agent_prompts_group(cx),
    ]
}

/// "Run with" (disabled while the page's switch is off), then one prompt per state waiting on
/// the user (`PromptSlot`), single-line: a line break would submit early.
fn agent_prompts_group(cx: &App) -> SettingGroup {
    SettingGroup::new()
        .title("Agent prompts")
        .description(
            "A prompt to start an agent with on a merge request in that state, from its \
             right-click menu or A on the page, in a new tab in its project's folder (Subscribed \
             projects above), else the selected tab's. {iid}, {url}, {project} and {branch} are \
             filled in with its number, link, project path and source branch. Empty: no action.",
        )
        .items([prompt_agent_row(), checkout_row(cx), worktree_row()])
        .items(PromptSlot::ALL.map(prompt_row))
}

/// "Check out the merge request's branch first" (disabled while the page's switch is off, or runs
/// get a separate worktree, as its description then says).
fn checkout_row(cx: &App) -> SettingItem {
    gated_switch_row(
        CHECKOUT_TITLE,
        checkout_description(settings_file::settings(cx).gitlab_run_in_worktree),
        SettingsField::new(
            |settings| settings.gitlab_checkout_branch,
            |settings, value| settings.gitlab_checkout_branch = value,
        ),
        checkout_editable,
    )
    .keywords(CHECKOUT_KEYWORDS)
}

fn checkout_description(worktree_on: bool) -> String {
    let mut description = CHECKOUT_DESCRIPTION.to_owned();
    if worktree_on {
        description.push_str(&format!(" Not used while {WORKTREE_TITLE} is on."));
    }
    description
}

/// Whether the checkout switch can change: the page's switch is on and runs don't get a worktree.
fn checkout_editable(cx: &App) -> bool {
    subscriptions_editable(cx) && !settings_file::settings(cx).gitlab_run_in_worktree
}

/// "Run in a separate worktree" (disabled while the page's switch is off).
fn worktree_row() -> SettingItem {
    gated_switch_row(
        WORKTREE_TITLE,
        "A run in a project's folder opens in a git worktree of its own for the merge request, \
         next to that folder, so your uncommitted work there stays as it is. Used instead of \
         checking out the branch. The worktree has no ignored files (dependencies, .env).",
        SettingsField::new(
            |settings| settings.gitlab_run_in_worktree,
            |settings, value| settings.gitlab_run_in_worktree = value,
        ),
        subscriptions_editable,
    )
    .keywords(WORKTREE_KEYWORDS)
}

fn prompt_agent_row() -> SettingItem {
    let options: Vec<DropdownOption> = workspace_model::agents()
        .map(|agent| DropdownOption::new(agent.cli_selector(), agent.label()))
        .collect();
    let choices =
        DropdownChoices::new(options, |value| value.to_owned().into()).state(|cx| ControlState {
            enabled: subscriptions_editable(cx),
            caption: None,
        });
    dropdown_row(
        "Run with",
        "The agent the prompts start, with its launch arguments from Settings → Terminal.",
        choices,
        SettingsField::new(
            |settings| settings.prompt_agent().cli_selector().to_owned(),
            |settings, agent| settings.gitlab_prompt_agent = agent,
        ),
    )
    .keywords(PROMPT_KEYWORDS)
}

fn prompt_row(slot: PromptSlot) -> SettingItem {
    gated_text_row(
        slot.title(),
        slot.description(),
        slot.placeholder(),
        SettingsField::new(
            move |settings| settings.agent_prompt(slot).unwrap_or_default().to_owned(),
            move |settings, prompt| settings.set_agent_prompt(slot, prompt),
        ),
        subscriptions_editable,
    )
    .keywords(PROMPT_KEYWORDS)
}

/// "Show reviewers", the order of To review and whose merge requests notify (disabled while the
/// page's switch is off).
fn reviewers_group() -> SettingGroup {
    SettingGroup::new()
        .title("Reviewers")
        .description("The reviewers assigned to each merge request on GitLab.")
        .items([
            show_reviewers_row(),
            my_reviews_first_row(),
            notify_my_reviews_row(),
        ])
}

fn show_reviewers_row() -> SettingItem {
    gated_switch_row(
        "Show reviewers",
        "Say on each merge request's row who its reviewers are, with you first and in bold.",
        SettingsField::new(
            |settings| settings.gitlab_show_reviewers,
            |settings, value| settings.gitlab_show_reviewers = value,
        ),
        subscriptions_editable,
    )
    .keywords(REVIEWER_KEYWORDS)
}

fn my_reviews_first_row() -> SettingItem {
    gated_switch_row(
        "List merge requests I review first",
        "In To review, put the projects with a merge request you are a reviewer of first, and \
         those merge requests first in their project.",
        SettingsField::new(
            |settings| settings.gitlab_my_reviews_first,
            |settings, value| settings.gitlab_my_reviews_first = value,
        ),
        subscriptions_editable,
    )
    .keywords(REVIEWER_KEYWORDS)
}

fn notify_my_reviews_row() -> SettingItem {
    gated_switch_row(
        "Only notify me of merge requests I review",
        "Toasts and reminders about others' merge requests come only for those you are a \
         reviewer of: one with no reviewer assigned doesn't notify. Yours still do.",
        SettingsField::new(
            |settings| settings.gitlab_notify_my_reviews_only,
            |settings, value| settings.gitlab_notify_my_reviews_only = value,
        ),
        subscriptions_editable,
    )
    .keywords(NOTIFY_KEYWORDS)
}

/// The Reminders switch (disabled while the page's switch is off), then its two delays
/// (disabled while either is off).
fn reminders_group() -> SettingGroup {
    SettingGroup::new()
        .title("Reminders")
        .description("Reminders about merge requests waiting on you, while they wait.")
        .items([
            reminders_switch_row(),
            remind_after_row(),
            remind_again_row(),
        ])
}

fn reminders_switch_row() -> SettingItem {
    gated_switch_row(
        "Reminders",
        "Remind you of a merge request someone else marked ready that nobody reviewed, or that \
         you are a reviewer of and didn't review, of yours that reviewers commented on and you \
         haven't answered or pushed to since, and of one \
         whose author answered while threads you commented in are still open. Drafts never \
         remind.",
        SettingsField::new(
            |settings| settings.gitlab_reminders.is_on(),
            |settings, value| settings.gitlab_reminders = FeatureSwitch::new(value),
        ),
        subscriptions_editable,
    )
    .keywords(REMINDER_KEYWORDS)
}

fn remind_after_row() -> SettingItem {
    gated_slider_row(
        "Remind after",
        "Hours a merge request waits on you before the first reminder, counted from GitLab's \
         time of what made it wait.",
        REMINDER_SLIDER,
        SettingsField::new(
            |settings| settings.gitlab_remind_after_hours.hours() as f32,
            |settings, hours| {
                settings.gitlab_remind_after_hours = ReminderHours::new(f64::from(hours));
            },
        ),
        reminders_editable,
    )
    .keywords(REMINDER_KEYWORDS)
}

fn remind_again_row() -> SettingItem {
    gated_slider_row(
        "Remind again every",
        "Hours between reminders while the merge request still waits on you.",
        REMINDER_SLIDER,
        SettingsField::new(
            |settings| settings.gitlab_remind_again_hours.hours() as f32,
            |settings, hours| {
                settings.gitlab_remind_again_hours = ReminderHours::new(f64::from(hours));
            },
        ),
        reminders_editable,
    )
    .keywords(REMINDER_KEYWORDS)
}

/// Whether the reminder delays can change: the page's switch and the Reminders switch are on.
fn reminders_editable(cx: &App) -> bool {
    subscriptions_editable(cx) && settings_file::settings(cx).gitlab_reminders.is_on()
}

/// The URL's subscribed projects, each with its ×, then "Add projects…". With the page's
/// switch off they show disabled, kept.
fn subscriptions_group(cx: &App) -> SettingGroup {
    let settings = settings_file::settings(cx);
    let url = settings.gitlab_url.clone();
    let rows: Vec<_> = settings
        .gitlab_subscriptions
        .projects(&url)
        .iter()
        .map(|project| subscription_row(&url, project))
        .collect();
    SettingGroup::new()
        .title("Subscribed projects")
        .description("The projects of this GitLab server whose open merge requests the page lists.")
        .items(rows)
        .item(add_projects_row())
        .item(check_every_row())
        .item(ignore_comments_row())
}

/// "Check every" N minutes: how often the subscribed projects' merge requests are listed.
fn check_every_row() -> SettingItem {
    gated_slider_row(
        "Check every",
        "Minutes between checks of the subscribed projects' open merge requests, from the first \
         time the page opens in a run. Refresh (R) on the page checks at once.",
        CHECK_SLIDER,
        SettingsField::new(
            |settings| settings.gitlab_check_minutes.minutes() as f32,
            |settings, minutes| {
                settings.gitlab_check_minutes = CheckInterval::new(f64::from(minutes));
            },
        ),
        subscriptions_editable,
    )
    .keywords(CHECK_KEYWORDS)
}

/// "Ignore comments from": the usernames whose comments don't count.
fn ignore_comments_row() -> SettingItem {
    gated_text_row(
        "Ignore comments from",
        "Usernames, separated by commas, whose comments count in no state, alert, dot or \
         reminder: bots such as SonarQube or CI.",
        "sonarqube, ci-bot",
        SettingsField::new(
            |settings| settings.gitlab_ignore_comments_from.clone(),
            |settings, usernames| settings.gitlab_ignore_comments_from = usernames,
        ),
        subscriptions_editable,
    )
    .keywords(IGNORE_KEYWORDS)
}

/// Whether subscriptions can change: the page's switch is on.
fn subscriptions_editable(cx: &App) -> bool {
    settings_file::merge_requests_page(cx)
}

/// A project's row: its folder field with Use (a suggestion), Browse… and the ×, then what
/// the folder holds (`folder_field`).
fn subscription_row(url: &str, project: &Project) -> SettingItem {
    let (url, id) = (url.to_owned(), project.id);
    SettingItem::new(
        project.path.clone(),
        SettingField::render(move |_, window, cx| {
            folder_field::folder_control(&url, id, window, cx)
        }),
    )
    .description(
        "The local folder of its repository: its merge requests' agent tabs open there, next \
         to its open tabs. Empty: the selected tab's folder.",
    )
    // Under the title: the field and the folder's line need the width.
    .layout(Axis::Vertical)
    .keywords(PROJECT_KEYWORDS)
}

/// The ×: unsubscribe at once, no confirmation (the picker subscribes again).
fn unsubscribe_button(url: String, id: u64, cx: &App) -> AnyElement {
    Button::new(SharedString::from(format!("gitlab-unsubscribe-{id}")))
        .icon(IconName::Close)
        .ghost()
        .xsmall()
        .tooltip("Unsubscribe")
        .disabled(!subscriptions_editable(cx))
        .on_click(move |_, _, cx| merge_request_poller::unsubscribe(&url, id, cx))
        .into_any_element()
}

fn add_projects_row() -> SettingItem {
    SettingItem::new(
        "Add projects",
        SettingField::render(|_, _, cx| add_projects_button(cx)),
    )
    .description(
        "Search your GitLab projects, or paste a project's path or URL to subscribe to one you \
         aren't a member of. Needs the GitLab URL and token; off with the Merge Requests page, \
         subscriptions kept.",
    )
    .keywords(PROJECT_KEYWORDS)
}

fn add_projects_button(cx: &App) -> AnyElement {
    let url_set = !settings_file::settings(cx).gitlab_url.is_empty();
    let enabled = url_set && subscriptions_editable(cx);
    div()
        .debug_selector(|| "gitlab-add-projects".into())
        .child(
            Button::new("gitlab-add-projects")
                .icon(IconName::Plus)
                .label("Add projects…")
                .outline()
                .small()
                .disabled(!enabled)
                .on_click(|_, window, cx| project_picker::open(window, cx)),
        )
        .into_any_element()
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
        .child(result_text("gitlab-connection-result".into(), line, cx))
        .child(
            div()
                .flex_none()
                .debug_selector(|| "gitlab-test-connection".into())
                .child(button),
        )
        .into_any_element()
}

/// An icon and the text (never color alone), cut to fit with the whole text in a tooltip.
fn result_text(id: SharedString, line: ResultLine, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (icon, color) = match line.tone {
        Tone::Fine => (IconName::CircleCheck, theme.success),
        Tone::Neutral => (IconName::Info, theme.muted_foreground),
        Tone::Busy => (IconName::LoaderCircle, theme.muted_foreground),
        Tone::Problem => (IconName::TriangleAlert, theme.warning),
    };
    let text = div()
        .id(id.clone())
        .debug_selector(move || id.to_string())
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

    #[gpui::test]
    fn the_checkout_switch_is_off_limits_while_runs_get_a_worktree(cx: &mut TestAppContext) {
        cx.update(|cx| {
            settings_file::init_in_memory(cx);
            settings_file::update(cx, |settings| settings.gitlab_checkout_branch = true);
            assert!(checkout_editable(cx) && subscriptions_editable(cx));
            settings_file::update(cx, |settings| settings.gitlab_run_in_worktree = true);
            assert!(!checkout_editable(cx) && subscriptions_editable(cx));
            assert!(settings_file::settings(cx).gitlab_checkout_branch, "kept");
            settings_file::update(cx, |settings| {
                settings.gitlab_run_in_worktree = false;
                settings.merge_requests_page = FeatureSwitch::new(false);
            });
            assert!(!checkout_editable(cx) && !subscriptions_editable(cx));
        });
        let end = "Not used while Run in a separate worktree is on.";
        assert!(checkout_description(true).ends_with(end));
        assert!(!checkout_description(false).contains(end));
    }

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

    struct SubscriptionsPage;

    impl Render for SubscriptionsPage {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let unsubscribe = unsubscribe_button(URL.to_owned(), 1, cx);
            div().flex().child(add_projects_button(cx)).child(
                div()
                    .debug_selector(|| "unsubscribe".into())
                    .child(unsubscribe),
            )
        }
    }

    /// The subscriptions' controls with `group/app` subscribed on `url` and the switch `on`.
    fn subscriptions_page(cx: &mut TestAppContext, url: &str, on: bool) -> VisualTestContext {
        cx.update(|cx| {
            gpui_kit::init(cx);
            settings_file::init_in_memory(cx);
            settings_file::update(cx, |settings| {
                settings.gitlab_url = url.to_owned();
                settings.merge_requests_page = FeatureSwitch::new(on);
                let project = Project {
                    id: 1,
                    path: "group/app".to_owned(),
                    folder: None,
                };
                settings.gitlab_subscriptions.subscribe(URL, project);
            });
        });
        let window =
            cx.add_window(|window, cx| Root::new(cx.new(|_| SubscriptionsPage), window, cx));
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        cx
    }

    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let bounds = cx.debug_bounds(selector).unwrap();
        cx.simulate_click(bounds.center(), Default::default());
        cx.run_until_parked();
    }

    fn subscribed(cx: &mut VisualTestContext) -> usize {
        cx.update(|_, cx| {
            settings_file::settings(cx)
                .gitlab_subscriptions
                .projects(URL)
                .len()
        })
    }

    fn dialog_open(cx: &mut VisualTestContext) -> bool {
        use gpui_kit::component::WindowExt;
        cx.update(|window, cx| window.has_active_dialog(cx))
    }

    #[gpui::test]
    fn add_projects_opens_the_picker_and_the_cross_unsubscribes(cx: &mut TestAppContext) {
        let mut cx = subscriptions_page(cx, URL, true);
        if !cfg!(debug_assertions) {
            return;
        }
        click(&mut cx, "unsubscribe");
        assert_eq!(subscribed(&mut cx), 0);
        click(&mut cx, "gitlab-add-projects");
        assert!(dialog_open(&mut cx));
    }

    #[gpui::test]
    fn with_the_switch_off_subscriptions_are_kept_and_cannot_change(cx: &mut TestAppContext) {
        let mut cx = subscriptions_page(cx, URL, false);
        if !cfg!(debug_assertions) {
            return;
        }
        click(&mut cx, "unsubscribe");
        assert_eq!(subscribed(&mut cx), 1);
        click(&mut cx, "gitlab-add-projects");
        assert!(!dialog_open(&mut cx));
    }

    #[gpui::test]
    fn the_reminder_delays_are_editable_only_with_both_switches_on(cx: &mut TestAppContext) {
        cx.update(|cx| {
            settings_file::init_in_memory(cx);
            assert!(
                reminders_editable(cx),
                "on by default, with no settings file"
            );
            for (page, reminders) in [(false, true), (true, false), (false, false)] {
                settings_file::update(cx, |settings| {
                    settings.merge_requests_page = FeatureSwitch::new(page);
                    settings.gitlab_reminders = FeatureSwitch::new(reminders);
                });
                assert!(
                    !reminders_editable(cx),
                    "page {page}, reminders {reminders}"
                );
            }
        });
    }

    #[gpui::test]
    fn add_projects_needs_the_url(cx: &mut TestAppContext) {
        let mut cx = subscriptions_page(cx, "", true);
        if !cfg!(debug_assertions) {
            return;
        }
        click(&mut cx, "gitlab-add-projects");
        assert!(!dialog_open(&mut cx));
    }
}
