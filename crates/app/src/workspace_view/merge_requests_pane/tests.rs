use gpui_kit::Focusable;
use gpui_kit::component::WindowExt;
use workspace_model::FeatureSwitch;
use workspace_model::git;
use workspace_model::gitlab::TokenState;
use workspace_model::gitlab::agent_prompt::AgentRun;
use workspace_model::gitlab::projects::Project;

use workspace_model::gitlab::seen::{Alert, AlertKind};

use super::super::ToggleMergeRequestsPage;
use super::super::tests::PanesHarness;
use crate::settings_page::SettingsStart;
use crate::shortcuts::{self, MERGE_REQUESTS_PAGE_KEYS};
use crate::terminal_view::test_sessions::{DetachedSessions, LastDetachedLaunch};
use crate::{gitlab_token, merge_request_poller, settings_file, tabs_file};

pub(super) const URL: &str = "https://gitlab.example.com";

/// Which of (Merge Requests, Git, Settings) shows, whether the selected tab shows, and which of
/// their rows are drawn. `debug_bounds` needs debug assertions: a release run skips the rows.
#[track_caller]
fn assert_pages(h: &mut PanesHarness, shown: (bool, bool, bool, bool), rows: (bool, bool, bool)) {
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    let actual = h.cx.update(|_, cx| {
        let workspace = workspace.read(cx);
        (
            workspace.merge_requests.shows_page(),
            workspace.git.shows_page(),
            workspace.settings.shows_page(),
            workspace.current_index().is_some(),
        )
    });
    assert_eq!(actual, shown);
    if cfg!(debug_assertions) {
        let drawn = (
            h.cx.debug_bounds("merge-requests-row").is_some(),
            h.cx.debug_bounds("git-row").is_some(),
            h.cx.debug_bounds("settings-row").is_some(),
        );
        assert_eq!(drawn, rows);
    }
}

pub(super) fn open(h: &mut PanesHarness) {
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_merge_requests(window, cx)));
    h.cx.run_until_parked();
}

fn page_focused(h: &mut PanesHarness) -> bool {
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        workspace
            .read(cx)
            .merge_requests
            .focus(cx)
            .is_some_and(|focus| focus.is_focused(window))
    })
}

fn terminal_focused(h: &mut PanesHarness) -> bool {
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        workspace.read(cx).tabs[0]
            .view
            .focus_handle(cx)
            .is_focused(window)
    })
}

fn press(h: &mut PanesHarness, keys: &str) {
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    h.cx.simulate_keystrokes(keys);
    h.cx.run_until_parked();
}

pub(super) fn set_switch(h: &mut PanesHarness, on: bool) {
    h.cx.update(|_, cx| {
        settings_file::update(cx, |settings| {
            settings.merge_requests_page = FeatureSwitch::new(on);
        });
    });
    h.cx.run_until_parked();
}

fn set_url(h: &mut PanesHarness, url: &str) {
    h.cx.update(|_, cx| settings_file::update(cx, |settings| settings.gitlab_url = url.into()));
    h.cx.run_until_parked();
}

fn token_state(h: &mut PanesHarness) -> TokenState {
    h.cx.update(|_, cx| gitlab_token::token_state(URL, cx))
}

#[gpui::test]
fn the_page_replaces_the_tab_and_the_button_gives_it_back(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("mr-page-toggle", cx);
    open(&mut h);
    assert_pages(&mut h, (true, false, false, false), (true, false, false));
    assert!(page_focused(&mut h));

    // The button again, with the page focused, closes it and its row.
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| workspace.update(cx, |w, cx| w.toggle_merge_requests(window, cx)));
    h.cx.run_until_parked();
    assert_pages(&mut h, (false, false, false, true), (false, false, false));
    assert!(terminal_focused(&mut h));
}

#[gpui::test]
fn the_three_pages_take_turns(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("mr-page-turns", cx);
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_git(window, cx)));
    open(&mut h);
    assert_pages(&mut h, (true, false, false, false), (true, true, false));
    assert!(page_focused(&mut h));

    h.cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_settings(window, cx)));
    h.cx.run_until_parked();
    assert_pages(&mut h, (false, false, true, false), (true, true, true));

    open(&mut h);
    assert_pages(&mut h, (true, false, false, false), (true, true, true));
    h.cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_git(window, cx)));
    h.cx.run_until_parked();
    assert_pages(&mut h, (false, true, false, false), (true, true, true));

    // Selecting the tab hides the page; the rows stay, and selecting the row comes back.
    h.cx.update(|window, cx| workspace.update(cx, |w, cx| w.activate(0, window, cx)));
    h.cx.run_until_parked();
    assert_pages(&mut h, (false, false, false, true), (true, true, true));
    open(&mut h);
    assert_pages(&mut h, (true, false, false, false), (true, true, true));
}

#[gpui::test]
fn ctrl_shift_w_closes_the_row_and_without_tabs_shows_the_empty_state(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = PanesHarness::new("mr-page-close", cx);
    open(&mut h);
    press(&mut h, "ctrl-shift-w");
    assert_pages(&mut h, (false, false, false, true), (false, false, false));
    assert!(terminal_focused(&mut h));

    let workspace = h.workspace.clone();
    open(&mut h);
    h.cx.update(|window, cx| workspace.update(cx, |w, cx| w.close_tab(0, window, cx)));
    h.cx.run_until_parked();
    assert!(h.cx.update(|_, cx| workspace.read(cx).merge_requests.shows_page()));
    h.cx.update(|window, cx| workspace.update(cx, |w, cx| w.close_active(window, cx)));
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    h.cx.run_until_parked();
    h.cx.update(|window, cx| {
        let workspace = workspace.read(cx);
        assert!(!workspace.shows_page() && !workspace.merge_requests.open);
        assert!(workspace.empty_focus.is_focused(window));
    });
}

#[gpui::test]
fn the_key_opens_the_page_and_goes_back_to_the_tab(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("mr-page-key", cx);
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| workspace.update(cx, |w, cx| w.focus_active(window, cx)));
    press(&mut h, MERGE_REQUESTS_PAGE_KEYS);
    assert_pages(&mut h, (true, false, false, false), (true, false, false));
    assert!(page_focused(&mut h));

    // Even after the tab list took the keyboard, the key goes back to the tab.
    h.cx.update(|window, cx| {
        let list = workspace.read(cx).tab_list.focus.clone();
        window.focus(&list, cx);
    });
    press(&mut h, MERGE_REQUESTS_PAGE_KEYS);
    assert_pages(&mut h, (false, false, false, true), (false, false, false));
    assert!(terminal_focused(&mut h));
}

#[gpui::test]
fn nothing_opens_the_page_while_the_switch_is_off(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("mr-page-off", cx);
    let workspace = h.workspace.clone();
    set_switch(&mut h, false);
    h.cx.update(|window, cx| workspace.update(cx, |w, cx| w.focus_active(window, cx)));
    press(&mut h, MERGE_REQUESTS_PAGE_KEYS);
    assert!(terminal_focused(&mut h));
    h.cx.update(|window, cx| {
        workspace.update(cx, |w, cx| {
            w.toggle_merge_requests(window, cx);
            w.open_merge_requests(window, cx);
        })
    });
    assert_pages(&mut h, (false, false, false, true), (false, false, false));
    assert!(h.cx.update(|_, cx| workspace.read(cx).merge_requests.page.is_none()));
}

#[gpui::test]
fn switching_off_closes_the_page_live_and_keeps_it(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("mr-page-switch-off", cx);
    let workspace = h.workspace.clone();
    open(&mut h);
    let page =
        h.cx.update(|_, cx| workspace.read(cx).merge_requests.page.clone().unwrap());
    // The title bar draws the button while `enabled` (Buttons record no debug bounds).
    let button = |h: &mut PanesHarness| {
        h.cx.update(|_, cx| workspace.read(cx).merge_requests.enabled())
    };
    assert!(button(&mut h));

    set_switch(&mut h, false);
    assert_pages(&mut h, (false, false, false, true), (false, false, false));
    assert!(terminal_focused(&mut h));
    assert!(!button(&mut h));
    let kept =
        h.cx.update(|_, cx| workspace.read(cx).merge_requests.page.clone().unwrap());
    assert_eq!(kept, page);

    // Back on: the button returns, the row only once the page opens.
    set_switch(&mut h, true);
    assert_pages(&mut h, (false, false, false, true), (false, false, false));
    assert!(button(&mut h));
}

#[cfg(not(target_os = "macos"))]
#[gpui::test]
fn the_button_tooltip_names_the_key(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("mr-page-tooltip", cx);
    let tooltip = h
        .cx
        .update(|_, cx| shortcuts::with_shortcut("Merge Requests", &ToggleMergeRequestsPage, cx));
    assert_eq!(tooltip.as_ref(), "Merge Requests (Ctrl+Shift+M)");
}

#[gpui::test]
fn the_token_is_read_only_once_the_page_opens(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("mr-page-token", cx);
    set_url(&mut h, URL);
    assert_eq!(token_state(&mut h), TokenState::Unread);
    open(&mut h);
    assert_eq!(token_state(&mut h), TokenState::Missing);
}

#[gpui::test]
fn enter_while_not_connected_opens_settings_on_merge_requests(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("mr-page-open-settings", cx);
    let workspace = h.workspace.clone();
    open(&mut h);
    press(&mut h, "enter");
    assert_pages(&mut h, (false, false, true, false), (true, false, true));
    h.cx.update(|window, cx| {
        let workspace = workspace.read(cx);
        assert_eq!(workspace.settings.start(), SettingsStart::MergeRequests);
        assert!(workspace.settings.focus().is_focused(window));
    });
    // The Merge Requests settings page is the one drawn (its Connection row).
    if cfg!(debug_assertions) {
        assert!(h.cx.debug_bounds("gitlab-connection-result").is_some());
    }

    // Settings opened from their button, after a frame without them, start on the first page.
    h.cx.update(|window, cx| workspace.update(cx, |w, cx| w.close_settings(window, cx)));
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    h.cx.update(|window, cx| workspace.update(cx, |w, cx| w.open_settings(window, cx)));
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    assert_eq!(
        h.cx.update(|_, cx| workspace.read(cx).settings.start()),
        SettingsStart::First
    );
    if cfg!(debug_assertions) {
        assert!(h.cx.debug_bounds("gitlab-connection-result").is_none());
    }
}

fn connect(h: &mut PanesHarness) {
    set_url(h, URL);
    h.cx.update(|_, cx| gitlab_token::save(URL, "glpat-secret".into(), cx));
    h.cx.run_until_parked();
}

fn subscribe(h: &mut PanesHarness) {
    h.cx.update(|_, cx| {
        settings_file::update(cx, |settings| {
            let project = Project {
                id: 1,
                path: "group/app".to_owned(),
                folder: None,
            };
            settings.gitlab_subscriptions.subscribe(URL, project);
        })
    });
    h.cx.run_until_parked();
}

fn picker_open(h: &mut PanesHarness) -> bool {
    h.cx.update(|window, cx| window.has_active_dialog(cx))
}

#[gpui::test]
fn enter_with_nothing_subscribed_opens_the_picker_and_escape_gives_the_page_back(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = PanesHarness::new("mr-page-connected", cx);
    connect(&mut h);
    open(&mut h);
    assert_eq!(token_state(&mut h), TokenState::Stored);
    press(&mut h, "enter");
    assert!(picker_open(&mut h));
    assert_pages(&mut h, (true, false, false, false), (true, false, false));
    // The page's key goes nowhere while the picker holds the keyboard.
    press(&mut h, "ctrl-shift-m");
    assert!(picker_open(&mut h));
    assert_pages(&mut h, (true, false, false, false), (true, false, false));
    press(&mut h, "escape");
    assert!(!picker_open(&mut h));
    assert!(page_focused(&mut h));
}

#[gpui::test]
fn the_empty_state_button_opens_the_picker(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("mr-page-subscribe-button", cx);
    connect(&mut h);
    open(&mut h);
    if !cfg!(debug_assertions) {
        return;
    }
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    let button = h.cx.debug_bounds("merge-requests-button").unwrap();
    h.cx.simulate_click(button.center(), Default::default());
    h.cx.run_until_parked();
    assert!(picker_open(&mut h));
}

#[gpui::test]
fn with_subscriptions_the_header_button_and_p_open_the_picker(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("mr-page-projects", cx);
    connect(&mut h);
    subscribe(&mut h);
    open(&mut h);
    press(&mut h, "p");
    assert!(picker_open(&mut h));
    press(&mut h, "escape");
    assert!(page_focused(&mut h));
    // Enter has nothing to press here.
    press(&mut h, "enter");
    assert!(!picker_open(&mut h));
    if !cfg!(debug_assertions) {
        return;
    }
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    let button = h.cx.debug_bounds("merge-requests-projects").unwrap();
    h.cx.simulate_click(button.center(), Default::default());
    h.cx.run_until_parked();
    assert!(picker_open(&mut h));
}

#[gpui::test]
fn p_does_nothing_while_not_connected(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("mr-page-p-offline", cx);
    subscribe(&mut h);
    open(&mut h);
    press(&mut h, "p");
    assert!(!picker_open(&mut h));
}

fn set_new_count(h: &mut PanesHarness, count: usize) {
    h.cx.update(|_, cx| merge_request_poller::inject_new_count(count, cx));
    h.cx.run_until_parked();
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
}

/// Whether the row's and the button's chips are drawn (always false without debug assertions).
fn chips_drawn(h: &mut PanesHarness) -> (bool, bool) {
    (
        h.cx.debug_bounds("merge-requests-row-count").is_some(),
        h.cx.debug_bounds("open-merge-requests-count").is_some(),
    )
}

#[gpui::test]
fn the_new_count_shows_on_the_row_and_the_button_but_not_at_zero(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = PanesHarness::new("mr-new-count", cx);
    set_switch(&mut h, true);
    set_new_count(&mut h, 2);
    let workspace = h.workspace.clone();
    let state = |h: &mut PanesHarness| {
        h.cx.update(|_, cx| {
            let workspace = workspace.read(cx);
            (
                workspace.merge_requests.new_count,
                workspace.merge_requests_tooltip(cx),
            )
        })
    };
    let (count, tooltip) = state(&mut h);
    assert_eq!(count, 2);
    assert!(
        tooltip.ends_with(" · 2 merge requests with something new"),
        "{tooltip}"
    );
    if cfg!(debug_assertions) {
        assert_eq!(
            chips_drawn(&mut h),
            (false, true),
            "no row while it is closed"
        );
    }
    open(&mut h);
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    if cfg!(debug_assertions) {
        assert_eq!(chips_drawn(&mut h), (true, true), "selected");
    }
    // Back to the tab: the row stays, unselected, with its chip.
    h.cx.update(|window, cx| workspace.update(cx, |w, cx| w.activate(0, window, cx)));
    h.cx.run_until_parked();
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    if cfg!(debug_assertions) {
        assert_eq!(chips_drawn(&mut h), (true, true), "unselected");
    }
    set_new_count(&mut h, 0);
    let (count, tooltip) = state(&mut h);
    assert_eq!(count, 0);
    assert!(!tooltip.contains("something new"), "{tooltip}");
    if cfg!(debug_assertions) {
        assert_eq!(chips_drawn(&mut h), (false, false), "nothing at zero");
    }
}

pub(super) fn alert(iid: u64) -> Alert {
    Alert {
        key: (3, iid),
        title: format!("MR {iid}"),
        project_path: "group/app".to_owned(),
        news: vec![AlertKind::ReadyForReview],
    }
}

pub(super) fn raise(h: &mut PanesHarness, alerts: Vec<Alert>) {
    h.cx.update(|_, cx| merge_request_poller::inject_alerts(alerts, cx));
    h.cx.run_until_parked();
}

pub(super) fn toasts(h: &mut PanesHarness) -> usize {
    h.cx.update(|window, cx| window.notifications(cx).len())
}

/// Make the window active; the harness's starts inactive.
pub(super) fn activate(h: &mut PanesHarness) {
    h.cx.update(|window, _| window.activate_window());
    h.cx.run_until_parked();
}

pub(super) fn clear_toasts(h: &mut PanesHarness) {
    h.cx.update(|window, cx| window.clear_notifications(cx));
    h.cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    h.cx.run_until_parked();
}

#[gpui::test]
fn alerts_toast_one_per_merge_request_or_one_summary(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("mr-alert-toasts", cx);
    raise(&mut h, vec![alert(1), alert(2)]);
    assert_eq!(toasts(&mut h), 2);
    raise(&mut h, vec![alert(1)]);
    assert_eq!(toasts(&mut h), 2, "a newer alert replaces the older");
    clear_toasts(&mut h);
    raise(&mut h, (1..=4).map(alert).collect());
    assert_eq!(toasts(&mut h), 1, "more than three: one summary");
}

#[gpui::test]
fn no_alert_toasts_while_the_page_shows_in_the_active_window_or_notifications_are_off(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = PanesHarness::new("mr-alert-gating", cx);
    h.cx.update(|_, cx| {
        settings_file::update(cx, |settings| {
            settings.in_app_notifications = FeatureSwitch::new(false);
        });
    });
    raise(&mut h, vec![alert(1)]);
    assert_eq!(toasts(&mut h), 0, "in-app notifications off");
    h.cx.update(|_, cx| {
        settings_file::update(cx, |settings| {
            settings.in_app_notifications = FeatureSwitch::new(true);
        });
    });
    h.cx.run_until_parked();
    assert_eq!(toasts(&mut h), 0, "held back for good");
    open(&mut h);
    activate(&mut h);
    raise(&mut h, vec![alert(2)]);
    assert_eq!(toasts(&mut h), 0, "the page shows");
    h.cx.deactivate_window();
    assert_eq!(toasts(&mut h), 0, "held back for good");
    activate(&mut h);
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| workspace.update(cx, |w, cx| w.activate(0, window, cx)));
    raise(&mut h, vec![alert(3)]);
    assert_eq!(toasts(&mut h), 1);
}

#[gpui::test]
fn a_toast_click_shows_the_page_with_the_keyboard(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("mr-alert-click", cx);
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        workspace.update(cx, |w, cx| w.show_merge_request(Some((3, 1)), window, cx));
    });
    h.cx.run_until_parked();
    assert_pages(&mut h, (true, false, false, false), (true, false, false));
    assert!(
        page_focused(&mut h),
        "the merge request left the list: the page alone"
    );
}

pub(super) fn reminder(iid: u64) -> Alert {
    Alert {
        news: vec![AlertKind::Reminder(
            "Reminder: no review yet, ready for 3 d".to_owned(),
        )],
        ..alert(iid)
    }
}

#[gpui::test]
fn reminders_toast_like_alerts_sharing_their_key(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("mr-reminder-toasts", cx);
    raise(&mut h, vec![reminder(1), alert(2)]);
    assert_eq!(toasts(&mut h), 2);
    raise(&mut h, vec![alert(1)]);
    assert_eq!(toasts(&mut h), 2, "an alert replaces the reminder's toast");
    raise(&mut h, vec![reminder(2)]);
    assert_eq!(toasts(&mut h), 2, "and a reminder the alert's");
    clear_toasts(&mut h);
    raise(&mut h, vec![reminder(1), alert(2), alert(3), alert(4)]);
    assert_eq!(toasts(&mut h), 1, "one summary");
}

#[gpui::test]
fn the_tooltip_mentions_reminders_only_when_one_is_counted_beyond_the_news(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = PanesHarness::new("mr-reminder-tooltip", cx);
    set_switch(&mut h, true);
    let workspace = h.workspace.clone();
    let tooltip = |h: &mut PanesHarness| {
        h.cx.update(|_, cx| workspace.read(cx).merge_requests_tooltip(cx))
    };
    set_new_count(&mut h, 2);
    h.cx.update(|_, cx| merge_request_poller::inject_reminder_keys([(0, 1)], cx));
    h.cx.run_until_parked();
    let text = tooltip(&mut h);
    assert!(
        text.ends_with(" · 2 merge requests with something new"),
        "a reminder on a row with news adds nothing: {text}"
    );
    h.cx.update(|_, cx| merge_request_poller::inject_reminder_keys([(0, 1), (0, 5)], cx));
    h.cx.run_until_parked();
    let text = tooltip(&mut h);
    assert!(
        text.ends_with(" · 3 merge requests with something new or a reminder"),
        "{text}"
    );
    h.cx.update(|_, cx| merge_request_poller::inject_reminder_keys([(0, 5)], cx));
    h.cx.run_until_parked();
    let text = tooltip(&mut h);
    assert!(
        text.ends_with(" · 3 merge requests with something new or a reminder"),
        "{text}"
    );
}

#[gpui::test]
fn the_count_takes_each_merge_request_with_news_or_a_reminder_once(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = PanesHarness::new("mr-reminder-count", cx);
    set_switch(&mut h, true);
    set_new_count(&mut h, 2);
    h.cx.update(|_, cx| merge_request_poller::inject_reminder_keys([(0, 1), (0, 5)], cx));
    h.cx.run_until_parked();
    let workspace = h.workspace.clone();
    let count =
        h.cx.update(|_, cx| workspace.read(cx).merge_requests.new_count);
    assert_eq!(count, 3, "(0, 1) has both");
}

#[gpui::test]
fn closing_a_merge_requests_toast_leaves_the_others(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("mr-close-toast", cx);
    raise(&mut h, vec![alert(1), alert(2)]);
    assert_eq!(toasts(&mut h), 2);
    h.cx.update(|window, cx| super::close_merge_request_toast((3, 1), window, cx));
    h.cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    h.cx.run_until_parked();
    assert_eq!(toasts(&mut h), 1, "!2's stays");
    h.cx.update(|window, cx| super::close_merge_request_toast((3, 9), window, cx));
    h.cx.run_until_parked();
    assert_eq!(toasts(&mut h), 1, "no toast for !9: nothing happens");
}

pub(super) fn claude_at(program: &str) -> crate::launcher::Launcher {
    use workspace_model::LauncherIcon;
    use workspace_model::agents::CLAUDE;

    crate::launcher::Launcher {
        id: "claude".to_owned(),
        label: "Claude Code".to_owned(),
        kind: term_core::SessionKind::Agent(CLAUDE),
        program: Some(program.into()),
        args: Vec::new(),
        icon: LauncherIcon::Agent(CLAUDE),
    }
}

pub(super) fn review_run() -> AgentRun {
    AgentRun {
        agent: workspace_model::agents::CLAUDE,
        prompt: "/gitlab-mr-review !7".to_owned(),
        project_id: 1,
        iid: 7,
        mine: false,
        branch: "fix-login".to_owned(),
        from_fork: false,
    }
}

pub(super) fn last_launch(h: &mut PanesHarness) -> term_core::LaunchSpec {
    h.cx.update(|_, cx| cx.global::<LastDetachedLaunch>().0.clone())
}

#[gpui::test]
fn a_run_opens_the_agent_below_with_the_prompt_for_its_first_start_only(
    cx: &mut gpui_kit::TestAppContext,
) {
    let launchers = std::rc::Rc::from([claude_at("/opt/claude")]);
    let mut h = PanesHarness::with_launchers("mr-run-agent", launchers, cx);
    h.cx.update(|_, cx| {
        cx.set_global(DetachedSessions);
        settings_file::update(cx, |settings| {
            settings.claude_args = "--allowedTools Bash".to_owned();
        });
    });
    open(&mut h);
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| workspace.update(cx, |w, cx| w.run_agent(&review_run(), window, cx)));
    h.cx.run_until_parked();
    let launch = last_launch(&mut h);
    assert_eq!(launch.program.as_deref(), Some("/opt/claude"));
    assert_eq!(
        launch.args,
        ["/gitlab-mr-review !7", "--allowedTools", "Bash"],
        "the prompt before the user's arguments"
    );
    assert_pages(&mut h, (false, false, false, true), (true, false, false));
    let (active, saved, focused) = h.cx.update(|window, cx| {
        let workspace = workspace.read(cx);
        let tab = &workspace.tabs[1];
        let focused = tab.view.focus_handle(cx).is_focused(window);
        (workspace.active, tab.spec.clone(), focused)
    });
    assert_eq!(active, 1, "the new tab, selected");
    assert!(focused, "the keyboard on its terminal");
    assert_eq!(
        saved.args,
        ["--allowedTools", "Bash"],
        "kept without the prompt"
    );
    let saved_tab = tabs_file::saved_tab(&saved, None, Default::default());
    assert_eq!(
        saved_tab.args,
        ["--allowedTools", "Bash"],
        "nor in tabs.json"
    );

    // Duplicate starts the saved launch: no prompt.
    h.cx.update(|window, cx| workspace.update(cx, |w, cx| w.duplicate_tab(1, window, cx)));
    h.cx.run_until_parked();
    assert_eq!(last_launch(&mut h).args, ["--allowedTools", "Bash"]);
}

#[gpui::test]
fn a_run_with_the_agent_not_found_warns_and_opens_nothing(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("mr-run-missing", cx);
    open(&mut h);
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| workspace.update(cx, |w, cx| w.run_agent(&review_run(), window, cx)));
    h.cx.run_until_parked();
    let (tabs, toasts) = h.cx.update(|window, cx| {
        (
            workspace.read(cx).tabs.len(),
            window.notifications(cx).len(),
        )
    });
    assert_eq!((tabs, toasts), (1, 1));
    assert!(page_focused(&mut h), "the page stays");
}

/// A git repository at `dir` whose origin is `group/app` on `URL`; false without git.
fn init_repo_at(dir: &std::path::Path) -> bool {
    std::fs::create_dir_all(dir).unwrap();
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .is_ok_and(|output| output.status.success())
    };
    let origin = "git@gitlab.example.com:group/app.git";
    git(&["init", "-q"]) && git(&["remote", "add", "origin", origin])
}

fn shell_in(folder: &std::path::Path) -> term_core::LaunchSpec {
    term_core::LaunchSpec::new(
        term_core::SessionKind::Shell,
        Some("/bin/sh".into()),
        Vec::new(),
        Some(folder.to_path_buf()),
    )
}

/// Project 1 (`group/app`) subscribed on `URL` with `folder` set, tabs detached.
pub(super) fn subscribe_with_folder(h: &mut PanesHarness, folder: &std::path::Path) {
    h.cx.update(|_, cx| {
        cx.set_global(DetachedSessions);
        settings_file::update(cx, |settings| {
            settings.gitlab_url = URL.to_owned();
            let subscriptions = &mut settings.gitlab_subscriptions;
            subscriptions.subscribe(URL, Project::new(1, "group/app"));
            subscriptions.set_folder(URL, 1, &folder.to_string_lossy());
        });
    });
}

#[gpui::test]
fn a_run_with_a_project_folder_opens_there_after_that_repositorys_tabs(
    cx: &mut gpui_kit::TestAppContext,
) {
    let launchers = std::rc::Rc::from([claude_at("/opt/claude")]);
    let mut h = PanesHarness::with_launchers("mr-run-folder", launchers, cx);
    let repo = h.folder.join("repo");
    if !init_repo_at(&repo) {
        return;
    }
    let (inside, elsewhere) = (repo.join("src"), h.folder.join("elsewhere"));
    std::fs::create_dir_all(&inside).unwrap();
    std::fs::create_dir_all(&elsewhere).unwrap();
    subscribe_with_folder(&mut h, &repo);
    let workspace = h.workspace.clone();
    // Tab 0 (not in the repository) selected; group G (collapsed): the repository's tab, then
    // another.
    let (first, in_repo, other, group) = h.cx.update(|window, cx| {
        workspace.update(cx, |w, cx| {
            let first = w.tabs[0].id;
            w.open_tab_or_notify(shell_in(&inside), window, cx);
            let in_repo = w.tabs.last().unwrap().id;
            w.open_tab_or_notify(shell_in(&elsewhere), window, cx);
            let other = w.tabs.last().unwrap().id;
            let group = w.layout.new_group_with(in_repo, "G").unwrap();
            w.layout.move_to_group(other, group);
            w.layout.group_mut(group).unwrap().collapsed = true;
            w.sync_order(cx);
            let index = w.tab_index(first).unwrap();
            w.activate(index, window, cx);
            (first, in_repo, other, group)
        })
    });
    open(&mut h);
    h.cx.update(|window, cx| workspace.update(cx, |w, cx| w.run_agent(&review_run(), window, cx)));
    h.cx.run_until_parked();
    assert_eq!(
        last_launch(&mut h).cwd,
        Some(repo.clone()),
        "in the project's folder"
    );
    let (members, selected, collapsed, focused, first_place) = h.cx.update(|window, cx| {
        let w = workspace.read(cx);
        let group = w.layout.group(group).unwrap();
        let selected = w.active_tab().unwrap();
        let focused = selected.view.focus_handle(cx).is_focused(window);
        let first_place = w.layout.group_of(first).map(|group| group.id);
        (
            group.tabs().to_vec(),
            selected.id,
            group.collapsed,
            focused,
            first_place,
        )
    });
    assert_eq!(members.len(), 3);
    assert_eq!(
        [members[0], members[2]],
        [in_repo, other],
        "after the repository's tab"
    );
    assert_eq!(selected, members[1], "the new tab, selected");
    assert!(!collapsed, "its group expanded");
    assert!(focused, "the keyboard on its terminal");
    assert_eq!(first_place, None, "the selected tab's group isn't used");
}

#[gpui::test]
fn a_run_whose_folder_is_gone_opens_nothing_and_says_so(cx: &mut gpui_kit::TestAppContext) {
    let launchers = std::rc::Rc::from([claude_at("/opt/claude")]);
    let mut h = PanesHarness::with_launchers("mr-run-no-folder", launchers, cx);
    let gone = h.folder.join("gone");
    subscribe_with_folder(&mut h, &gone);
    open(&mut h);
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| workspace.update(cx, |w, cx| w.run_agent(&review_run(), window, cx)));
    h.cx.run_until_parked();
    let (tabs, toasts) = h.cx.update(|window, cx| {
        (
            workspace.read(cx).tabs.len(),
            window.notifications(cx).len(),
        )
    });
    assert_eq!((tabs, toasts), (1, 1));
    assert!(page_focused(&mut h), "the page stays");
}

#[gpui::test]
fn a_run_with_a_folder_outside_any_repository_opens_there_below_the_selected_tab(
    cx: &mut gpui_kit::TestAppContext,
) {
    let launchers = std::rc::Rc::from([claude_at("/opt/claude")]);
    let mut h = PanesHarness::with_launchers("mr-run-outside", launchers, cx);
    let plain = h.folder.join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    if git::locate(&plain).is_some() {
        return;
    }
    subscribe_with_folder(&mut h, &plain);
    let workspace = h.workspace.clone();
    let first = h.cx.update(|_, cx| workspace.read(cx).tabs[0].id);
    open(&mut h);
    h.cx.update(|window, cx| workspace.update(cx, |w, cx| w.run_agent(&review_run(), window, cx)));
    h.cx.run_until_parked();
    assert_eq!(
        last_launch(&mut h).cwd,
        Some(plain),
        "in the project's folder"
    );
    let (order, selected) = h.cx.update(|_, cx| {
        let w = workspace.read(cx);
        (w.layout.tabs(), w.active_tab().map(|tab| tab.id))
    });
    assert_eq!(order.len(), 2);
    assert_eq!(order[0], first, "below the selected tab");
    assert_eq!(selected, Some(order[1]), "the new tab, selected");
}

/// Run `git <args>` in `dir` with a test identity and no hooks; false when it fails.
pub(super) fn git_in(dir: &std::path::Path, args: &[&str]) -> bool {
    std::process::Command::new("git")
        .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .is_ok_and(|output| output.status.success())
}

/// A clone at `folder/repo` of a bare "origin" holding `main` and `fix-login` (one commit
/// ahead, adding `fix.txt`), `main` checked out; `None` without git.
pub(super) fn clone_with_review_branch(folder: &std::path::Path) -> Option<std::path::PathBuf> {
    let (work, repo) = (folder.join("work"), folder.join("repo"));
    std::fs::create_dir_all(&work).unwrap();
    let commit = |name: &str| {
        std::fs::write(work.join(name), name).unwrap();
        git_in(&work, &["add", "."]) && git_in(&work, &["commit", "-q", "-m", name])
    };
    let made = git_in(&work, &["init", "-q", "-b", "main"])
        && commit("a.txt")
        && git_in(&work, &["switch", "-q", "-c", "fix-login"])
        && commit("fix.txt")
        && git_in(folder, &["clone", "-q", "--bare", "work", "origin"])
        && git_in(folder, &["clone", "-q", "-b", "main", "origin", "repo"]);
    made.then_some(repo)
}

pub(super) fn current_branch(repo: &std::path::Path) -> Option<String> {
    git::read_status(repo).ok()?.branch
}

pub(super) fn set_checkout(h: &mut PanesHarness, on: bool) {
    h.cx.update(|_, cx| {
        settings_file::update(cx, |settings| settings.gitlab_checkout_branch = on);
    });
}

/// Run `run` from the page and let it finish: (tabs, toasts).
pub(super) fn run_and_count(h: &mut PanesHarness, run: &AgentRun) -> (usize, usize) {
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| workspace.update(cx, |w, cx| w.run_agent(run, window, cx)));
    h.cx.run_until_parked();
    h.cx.update(|window, cx| {
        (
            workspace.read(cx).tabs.len(),
            window.notifications(cx).len(),
        )
    })
}

#[gpui::test]
fn with_checkout_on_the_branch_is_checked_out_before_the_tab_opens(
    cx: &mut gpui_kit::TestAppContext,
) {
    let launchers = std::rc::Rc::from([claude_at("/opt/claude")]);
    let mut h = PanesHarness::with_launchers("mr-run-checkout", launchers, cx);
    let Some(repo) = clone_with_review_branch(&h.folder) else {
        return;
    };
    subscribe_with_folder(&mut h, &repo);
    open(&mut h);

    // Off (the default): no git runs, the tab opens on the branch checked out.
    assert_eq!(run_and_count(&mut h, &review_run()), (2, 0));
    assert_eq!(current_branch(&repo).as_deref(), Some("main"));

    set_checkout(&mut h, true);
    open(&mut h);
    let (tabs, _) = run_and_count(&mut h, &review_run());
    assert_eq!(tabs, 3);
    // The "Checking out" toast closes animated.
    h.cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    h.cx.run_until_parked();
    let toasts = h.cx.update(|window, cx| window.notifications(cx).len());
    assert_eq!(toasts, 0, "the \"Checking out\" toast closed, no error");
    assert_eq!(current_branch(&repo).as_deref(), Some("fix-login"));
    assert!(repo.join("fix.txt").is_file());
    assert_eq!(last_launch(&mut h).cwd, Some(repo.clone()));
    let focused = h.cx.update(|window, cx| {
        let workspace = h.workspace.read(cx);
        let tab = workspace.active_tab().unwrap();
        tab.view.focus_handle(cx).is_focused(window)
    });
    assert!(focused, "the keyboard on the new tab's terminal");
}

#[gpui::test]
fn a_second_run_in_a_folder_being_checked_out_is_refused(cx: &mut gpui_kit::TestAppContext) {
    let launchers = std::rc::Rc::from([claude_at("/opt/claude")]);
    let mut h = PanesHarness::with_launchers("mr-run-checkout-twice", launchers, cx);
    let Some(repo) = clone_with_review_branch(&h.folder) else {
        return;
    };
    assert!(git_in(
        &h.folder.join("origin"),
        &["branch", "other", "main"]
    ));
    subscribe_with_folder(&mut h, &repo);
    set_checkout(&mut h, true);
    open(&mut h);
    let other = AgentRun {
        branch: "other".to_owned(),
        ..review_run()
    };
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.run_agent(&review_run(), window, cx);
            workspace.run_agent(&other, window, cx);
        })
    });
    h.cx.run_until_parked();
    h.cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    h.cx.run_until_parked();
    let tabs = workspace.read_with(&h.cx, |workspace, _| workspace.tabs.len());
    assert_eq!(tabs, 2, "one agent");
    assert_eq!(toasts(&mut h), 1, "the refusal");

    // Once the first ended, the folder is free again, whichever run that was.
    open(&mut h);
    let (tabs, _) = run_and_count(&mut h, &other);
    assert_eq!(tabs, 3);
    assert_eq!(current_branch(&repo).as_deref(), Some("other"));
}

#[gpui::test]
fn with_checkout_on_a_failed_fetch_leaves_only_the_error(cx: &mut gpui_kit::TestAppContext) {
    let launchers = std::rc::Rc::from([claude_at("/opt/claude")]);
    let mut h = PanesHarness::with_launchers("mr-run-checkout-gone", launchers, cx);
    let Some(repo) = clone_with_review_branch(&h.folder) else {
        return;
    };
    subscribe_with_folder(&mut h, &repo);
    set_checkout(&mut h, true);
    open(&mut h);
    let gone = AgentRun {
        branch: "gone".to_owned(),
        ..review_run()
    };
    run_and_count(&mut h, &gone);
    h.cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    h.cx.run_until_parked();
    let (tabs, toasts) = h.cx.update(|window, cx| {
        (
            h.workspace.read(cx).tabs.len(),
            window.notifications(cx).len(),
        )
    });
    assert_eq!((tabs, toasts), (1, 1), "no tab, only the error toast");
    assert_eq!(current_branch(&repo).as_deref(), Some("main"));
}

#[gpui::test]
fn with_checkout_on_changes_in_the_folder_open_nothing_and_say_why(
    cx: &mut gpui_kit::TestAppContext,
) {
    let launchers = std::rc::Rc::from([claude_at("/opt/claude")]);
    let mut h = PanesHarness::with_launchers("mr-run-checkout-dirty", launchers, cx);
    let Some(repo) = clone_with_review_branch(&h.folder) else {
        return;
    };
    std::fs::write(repo.join("a.txt"), "changed").unwrap();
    subscribe_with_folder(&mut h, &repo);
    set_checkout(&mut h, true);
    open(&mut h);
    assert_eq!(
        run_and_count(&mut h, &review_run()),
        (1, 1),
        "an error toast, no tab"
    );
    assert_eq!(current_branch(&repo).as_deref(), Some("main"));
    assert_eq!(
        std::fs::read_to_string(repo.join("a.txt")).unwrap(),
        "changed"
    );
    assert!(page_focused(&mut h), "the page stays");
}

#[gpui::test]
fn with_checkout_on_a_fork_or_a_folder_outside_git_opens_nothing(
    cx: &mut gpui_kit::TestAppContext,
) {
    let launchers = std::rc::Rc::from([claude_at("/opt/claude")]);
    let mut h = PanesHarness::with_launchers("mr-run-checkout-refused", launchers, cx);
    let Some(repo) = clone_with_review_branch(&h.folder) else {
        return;
    };
    subscribe_with_folder(&mut h, &repo);
    set_checkout(&mut h, true);
    open(&mut h);
    let fork = AgentRun {
        from_fork: true,
        ..review_run()
    };
    assert_eq!(
        run_and_count(&mut h, &fork),
        (1, 1),
        "a fork: an error toast"
    );
    assert_eq!(current_branch(&repo).as_deref(), Some("main"));

    let plain = h.folder.join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    if git::locate(&plain).is_some() {
        return;
    }
    subscribe_with_folder(&mut h, &plain);
    assert_eq!(
        run_and_count(&mut h, &review_run()),
        (1, 2),
        "not a repository: a toast"
    );
}
