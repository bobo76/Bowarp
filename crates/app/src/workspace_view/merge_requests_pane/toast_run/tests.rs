use std::rc::Rc;
use std::time::Duration;

use gpui_kit::{TestAppContext, point, px};
use workspace_model::gitlab::agent_prompt::PromptSlot;
use workspace_model::gitlab::merge_requests::{MergeRequest, Sections};
use workspace_model::gitlab::review_state::ReviewState;
use workspace_model::gitlab::seen::Alert;

use super::super::tests::{
    activate, alert, claude_at, clear_toasts, last_launch, raise, reminder, set_switch, toasts,
};
use super::*;
use crate::launcher::Launchers;
use crate::terminal_view::test_sessions::DetachedSessions;
use crate::workspace_view::tests::PanesHarness;
use crate::{merge_request_poller, settings_file};

const KEY: Key = (3, 1);

/// `alert`'s merge request, waiting for the user's review.
fn listed(iid: u64) -> MergeRequest {
    MergeRequest {
        project_id: 3,
        project_path: "group/app".to_owned(),
        iid,
        title: format!("MR {iid}"),
        web_url: format!("https://gitlab.example.com/group/app/-/merge_requests/{iid}"),
        source_branch: "fix-login".to_owned(),
        from_fork: false,
        author_id: 2,
        author: "Bob".to_owned(),
        reviewers: Vec::new(),
        draft: false,
        created: 0,
        updated_at: String::new(),
        updated: 0,
        review: ReviewState::WaitingForReview,
        approval: None,
        resolved_threads: None,
        reviewer_words: None,
        merge: None,
    }
}

fn list(h: &mut PanesHarness, to_review: Vec<MergeRequest>) {
    let sections = Sections {
        to_review,
        ..Sections::default()
    };
    h.cx.update(|_, cx| merge_request_poller::inject_sections(sections, cx));
    h.cx.run_until_parked();
}

fn set_prompt(h: &mut PanesHarness, slot: PromptSlot, prompt: &str) {
    let prompt = prompt.to_owned();
    h.cx.update(|_, cx| {
        settings_file::update(cx, |settings| settings.set_agent_prompt(slot, prompt));
    });
    h.cx.run_until_parked();
}

/// !1 to !4 listed with a prompt for their state, Claude Code installed; the window inactive.
fn harness(name: &str, cx: &mut TestAppContext) -> PanesHarness {
    let launchers = Rc::from([claude_at("/opt/claude")]);
    let mut h = PanesHarness::with_launchers(name, launchers, cx);
    h.cx.update(|_, cx| {
        cx.set_global(DetachedSessions);
        cx.set_global(Launchers(Rc::from([claude_at("/opt/claude")])));
    });
    list(&mut h, (1..=4).map(listed).collect());
    set_prompt(&mut h, PromptSlot::ReviewWaiting, "/review !{iid}");
    h
}

fn wait(h: &mut PanesHarness, seconds: u64) {
    for _ in 0..seconds * 10 {
        h.cx.executor().advance_clock(Duration::from_millis(100));
        h.cx.run_until_parked();
    }
}

/// Whether the toast of `alerts` shows "Run"; its toasts are gone after.
fn shows_run(h: &mut PanesHarness, alerts: Vec<Alert>) -> bool {
    raise(h, alerts);
    assert_eq!(toasts(h), 1);
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    let shown = h.cx.debug_bounds("merge-request-toast-run").is_some();
    clear_toasts(h);
    shown
}

fn offer(h: &mut PanesHarness) -> Offer {
    h.cx.update(|_, cx| agent_run::first_offer(KEY, cx))
        .expect("a run on !1")
}

fn run(h: &mut PanesHarness, offer: &Offer) {
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        workspace.update(cx, |w, cx| w.run_from_toast(KEY, offer, window, cx));
    });
    wait(h, 1);
}

fn tabs(h: &mut PanesHarness) -> usize {
    let workspace = h.workspace.clone();
    h.cx.update(|_, cx| workspace.read(cx).tabs.len())
}

/// Whether the page's row is in the sidebar, and whether the page shows.
fn page(h: &mut PanesHarness) -> (bool, bool) {
    let workspace = h.workspace.clone();
    h.cx.update(|_, cx| {
        let pane = &workspace.read(cx).merge_requests;
        (pane.open, pane.shown)
    })
}

/// The merge request selected on the page, which shows.
fn selected(h: &mut PanesHarness) -> Option<Key> {
    let workspace = h.workspace.clone();
    h.cx.update(|_, cx| {
        let page = workspace.read(cx).merge_requests.shown_page()?;
        page.read(cx).selected()
    })
}

#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds needs debug_assertions")]
fn run_shows_on_a_toast_about_one_merge_request_a_would_run_on(cx: &mut TestAppContext) {
    let mut h = harness("mr-toast-run-shown", cx);
    assert!(shows_run(&mut h, vec![alert(1)]));
    assert!(shows_run(&mut h, vec![reminder(1)]));
    assert!(!shows_run(&mut h, vec![alert(9)]), "not listed");
    assert!(!shows_run(&mut h, (1..=4).map(alert).collect()), "summary");
    set_prompt(&mut h, PromptSlot::ReviewWaiting, "-x");
    assert!(shows_run(&mut h, vec![alert(1)]), "refused: it says why");
    set_prompt(&mut h, PromptSlot::ReviewWaiting, " ");
    assert!(!shows_run(&mut h, vec![alert(1)]), "no prompt");
    set_prompt(&mut h, PromptSlot::ReviewWaiting, "/review !{iid}");
    h.cx.update(|_, cx| cx.set_global(Launchers(Rc::from([]))));
    assert!(!shows_run(&mut h, vec![alert(1)]), "agent not found");
}

#[gpui::test]
fn a_toast_with_run_hides_on_time_in_the_active_window(cx: &mut TestAppContext) {
    let mut h = harness("mr-toast-run-hides", cx);
    activate(&mut h);
    raise(&mut h, vec![alert(1)]);
    wait(&mut h, 4);
    assert_eq!(toasts(&mut h), 1);
    wait(&mut h, 2);
    assert_eq!(toasts(&mut h), 0);
}

#[gpui::test]
fn a_toast_with_run_stays_while_the_window_is_inactive(cx: &mut TestAppContext) {
    let mut h = harness("mr-toast-run-inactive", cx);
    raise(&mut h, vec![alert(1)]);
    wait(&mut h, 20);
    assert_eq!(toasts(&mut h), 1);
    activate(&mut h);
    wait(&mut h, 9);
    assert_eq!(toasts(&mut h), 1);
    wait(&mut h, 2);
    assert_eq!(toasts(&mut h), 0);
}

#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds needs debug_assertions")]
fn a_double_click_on_run_opens_one_tab_and_not_the_page(cx: &mut TestAppContext) {
    let mut h = harness("mr-toast-run-click", cx);
    activate(&mut h);
    raise(&mut h, vec![alert(1)]);
    wait(&mut h, 1);
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    let button = h.cx.debug_bounds("merge-request-toast-run").unwrap();
    h.cx.simulate_click(button.center(), Default::default());
    h.cx.simulate_click(button.center(), Default::default());
    wait(&mut h, 1);
    assert_eq!(tabs(&mut h), 2);
    assert_eq!(last_launch(&mut h).args, ["/review !1"]);
    assert_eq!(page(&mut h), (false, false), "never opened");
    assert_eq!(toasts(&mut h), 0);
    let workspace = h.workspace.clone();
    let (active, focused) = h.cx.update(|window, cx| {
        let workspace = workspace.read(cx);
        let focus = gpui_kit::Focusable::focus_handle(&workspace.tabs[1].view, cx);
        (workspace.active, focus.is_focused(window))
    });
    assert_eq!(
        (active, focused),
        (1, true),
        "the new tab, with the keyboard"
    );
}

#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds needs debug_assertions")]
fn a_click_beside_run_shows_the_page(cx: &mut TestAppContext) {
    let mut h = harness("mr-toast-run-beside", cx);
    activate(&mut h);
    raise(&mut h, vec![alert(1)]);
    wait(&mut h, 1);
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    let button = h.cx.debug_bounds("merge-request-toast-run").unwrap();
    let beside = point(button.left() - px(40.), button.center().y);
    h.cx.simulate_click(beside, Default::default());
    wait(&mut h, 1);
    assert_eq!(page(&mut h), (true, true));
    assert_eq!(tabs(&mut h), 1, "nothing ran");
}

#[gpui::test]
fn a_changed_offer_shows_the_row_instead_of_running(cx: &mut TestAppContext) {
    let mut h = harness("mr-toast-run-changed", cx);
    let raised_with = offer(&mut h);
    raise(&mut h, vec![alert(1)]);
    set_prompt(&mut h, PromptSlot::ReviewRecheck, "/recheck !{iid}");
    let moved = MergeRequest {
        review: ReviewState::ToRecheck,
        ..listed(1)
    };
    list(&mut h, vec![listed(2), moved]);
    run(&mut h, &raised_with);
    assert_eq!(tabs(&mut h), 1, "nothing ran");
    assert_eq!(page(&mut h), (true, true));
    assert_eq!(toasts(&mut h), 0, "its toast closed");
    assert_eq!(selected(&mut h), Some(KEY));
}

#[gpui::test]
fn a_merge_request_that_left_the_list_shows_the_page_alone(cx: &mut TestAppContext) {
    let mut h = harness("mr-toast-run-left", cx);
    let raised_with = offer(&mut h);
    list(&mut h, vec![listed(2)]);
    run(&mut h, &raised_with);
    assert_eq!(tabs(&mut h), 1);
    assert_eq!(page(&mut h), (true, true));
    assert_eq!(selected(&mut h), None);
}

#[gpui::test]
fn with_the_page_switched_off_since_run_only_closes_the_toast(cx: &mut TestAppContext) {
    let mut h = harness("mr-toast-run-page-off", cx);
    let raised_with = offer(&mut h);
    raise(&mut h, vec![alert(1)]);
    set_switch(&mut h, false);
    assert_eq!(offer(&mut h), raised_with, "the lists stay");
    run(&mut h, &raised_with);
    assert_eq!(toasts(&mut h), 0);
    assert_eq!(tabs(&mut h), 1, "nothing ran");
    assert_eq!(page(&mut h), (false, false));
}

#[gpui::test]
fn a_refused_prompt_says_why_and_opens_nothing(cx: &mut TestAppContext) {
    let mut h = harness("mr-toast-run-refused", cx);
    set_prompt(&mut h, PromptSlot::ReviewWaiting, "-x");
    let refused = offer(&mut h);
    raise(&mut h, vec![alert(1)]);
    run(&mut h, &refused);
    assert_eq!(toasts(&mut h), 1, "the error in place of the alert");
    assert_eq!(tabs(&mut h), 1);
    assert_eq!(page(&mut h), (false, false));
}
