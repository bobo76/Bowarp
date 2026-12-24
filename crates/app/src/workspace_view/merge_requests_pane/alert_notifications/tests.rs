use std::time::Duration;

use gpui_kit::{SystemNotification, SystemNotificationResponse, TestAppContext};
use workspace_model::FeatureSwitch;
use workspace_model::gitlab::seen::{Alert, AlertKind};

use super::super::close_merge_request_toast;
use super::super::tests::{activate, alert, open, raise, toasts};
use crate::workspace_view::tests::PanesHarness;
use crate::{app_identity, settings_file};

/// An inactive window with the (in-app, system) switches set. GPUI's test platform records the
/// system notifications: none reaches the system.
fn harness(name: &str, (in_app, system): (bool, bool), cx: &mut TestAppContext) -> PanesHarness {
    let mut h = PanesHarness::new(name, cx);
    h.cx.update(|_, cx| {
        settings_file::update(cx, |settings| {
            settings.in_app_notifications = FeatureSwitch::new(in_app);
            settings.system_merge_request_notifications = FeatureSwitch::new(system);
        });
        app_identity::follow_settings(cx);
    });
    h.cx.run_until_parked();
    h
}

/// The system notifications still up.
fn delivered(h: &mut PanesHarness) -> Vec<SystemNotification> {
    h.cx.delivered_system_notifications()
}

fn wait(h: &mut PanesHarness, seconds: u64) {
    for _ in 0..seconds * 10 {
        h.cx.executor().advance_clock(Duration::from_millis(100));
        h.cx.run_until_parked();
    }
}

fn page_shown(h: &mut PanesHarness) -> bool {
    let workspace = h.workspace.clone();
    h.cx.update(|_, cx| workspace.read(cx).merge_requests.shows_page())
}

#[gpui::test]
fn off_by_default_nothing_goes_to_the_system(cx: &mut TestAppContext) {
    let mut h = PanesHarness::new("mr-system-default", cx);
    h.cx.update(|_, cx| app_identity::follow_settings(cx));
    raise(&mut h, vec![alert(1)]);
    assert_eq!(toasts(&mut h), 1);
    assert!(h.cx.shown_system_notifications().is_empty());
}

#[gpui::test]
fn an_inactive_window_sends_the_toasts_words_beside_the_toast(cx: &mut TestAppContext) {
    let mut h = harness("mr-system-both", (true, true), cx);
    raise(&mut h, vec![alert(1), alert(2)]);
    assert_eq!(toasts(&mut h), 2);
    let sent = delivered(&mut h);
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].title, "MR 1");
    assert_eq!(
        sent[0].body,
        "group/app !1 · Ready for review, out of Draft"
    );
    assert!(sent[0].actions.is_empty());
}

#[gpui::test]
fn each_switch_works_alone_and_both_off_shows_nothing(cx: &mut TestAppContext) {
    let mut h = harness("mr-system-alone", (false, true), cx);
    raise(&mut h, vec![alert(1)]);
    assert_eq!(toasts(&mut h), 0);
    assert_eq!(delivered(&mut h).len(), 1);
    h.cx.update(|_, cx| {
        settings_file::update(cx, |settings| {
            settings.system_merge_request_notifications = FeatureSwitch::new(false);
        });
    });
    raise(&mut h, vec![alert(2)]);
    assert_eq!(toasts(&mut h), 0);
    assert_eq!(h.cx.shown_system_notifications().len(), 1, "both off");
}

#[gpui::test]
fn an_active_window_sends_nothing_nor_later(cx: &mut TestAppContext) {
    let mut h = harness("mr-system-active", (true, true), cx);
    activate(&mut h);
    raise(&mut h, vec![alert(1)]);
    assert_eq!(toasts(&mut h), 1);
    open(&mut h);
    raise(&mut h, vec![alert(2)]);
    assert_eq!(toasts(&mut h), 1, "the page shows");
    h.cx.deactivate_window();
    h.cx.run_until_parked();
    assert!(h.cx.shown_system_notifications().is_empty());
}

#[gpui::test]
fn more_than_three_send_the_summary_alone(cx: &mut TestAppContext) {
    let mut h = harness("mr-system-summary", (true, true), cx);
    raise(&mut h, (1..=4).map(alert).collect());
    let sent = delivered(&mut h);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].title, "4 merge requests have news");
    assert_eq!(sent[0].body, "");
}

#[gpui::test]
fn a_newer_one_replaces_the_older(cx: &mut TestAppContext) {
    let mut h = harness("mr-system-replaced", (true, true), cx);
    raise(&mut h, vec![alert(1)]);
    let newer = Alert {
        news: vec![AlertKind::PipelineFailed],
        ..alert(1)
    };
    raise(&mut h, vec![newer]);
    let sent = delivered(&mut h);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].body, "group/app !1 · Pipeline failed");
    assert_eq!(toasts(&mut h), 1);
}

#[gpui::test]
fn a_newer_toast_in_the_active_window_withdraws_the_older_system_one(cx: &mut TestAppContext) {
    let mut h = harness("mr-system-stale", (true, true), cx);
    raise(&mut h, vec![alert(1)]);
    activate(&mut h);
    raise(&mut h, vec![alert(1)]);
    assert!(delivered(&mut h).is_empty());
    assert_eq!(toasts(&mut h), 1);
}

#[gpui::test]
fn a_click_brings_the_window_to_the_front_and_shows_the_page(cx: &mut TestAppContext) {
    let mut h = harness("mr-system-click", (true, true), cx);
    raise(&mut h, vec![alert(1)]);
    assert!(!page_shown(&mut h));
    let tag = delivered(&mut h).remove(0).tag;
    h.cx.simulate_system_notification_response(SystemNotificationResponse {
        tag,
        action_id: None,
    });
    h.cx.run_until_parked();
    assert!(page_shown(&mut h));
    assert!(h.cx.update(|window, _| window.is_window_active()));
    wait(&mut h, 1);
    assert_eq!(toasts(&mut h), 0, "its toast closed");
}

#[gpui::test]
fn closing_the_toast_withdraws_the_system_one(cx: &mut TestAppContext) {
    let mut h = harness("mr-system-closed", (true, true), cx);
    raise(&mut h, vec![alert(1), alert(2)]);
    h.cx.update(|window, cx| close_merge_request_toast((3, 1), window, cx));
    h.cx.run_until_parked();
    let left: Vec<_> = delivered(&mut h)
        .into_iter()
        .map(|sent| sent.title)
        .collect();
    assert_eq!(left, ["MR 2"]);
}

#[gpui::test]
fn names_show_as_they_are_where_a_body_is_read_as_markup(cx: &mut TestAppContext) {
    let mut h = harness("mr-system-markup", (false, true), cx);
    let commented = Alert {
        news: vec![AlertKind::Commented {
            name: "R&D <bot>".to_owned(),
        }],
        ..alert(1)
    };
    raise(&mut h, vec![commented]);
    let name = if cfg!(any(windows, target_os = "macos")) {
        "R&D <bot>"
    } else {
        "R&amp;D &lt;bot&gt;"
    };
    assert_eq!(
        delivered(&mut h)[0].body,
        format!("group/app !1 · {name} commented")
    );
}

#[gpui::test]
fn one_replacing_a_toast_with_toasts_now_off_is_still_withdrawn(cx: &mut TestAppContext) {
    let mut h = harness("mr-system-after-toast", (true, true), cx);
    raise(&mut h, vec![alert(1)]);
    wait(&mut h, 1);
    h.cx.update(|_, cx| {
        settings_file::update(cx, |settings| {
            settings.in_app_notifications = FeatureSwitch::new(false);
        });
    });
    raise(&mut h, vec![alert(1)]);
    wait(&mut h, 1);
    assert_eq!(toasts(&mut h), 0);
    assert_eq!(delivered(&mut h).len(), 1);
    activate(&mut h);
    wait(&mut h, 11);
    assert!(delivered(&mut h).is_empty());
}

#[gpui::test]
fn being_back_a_while_withdraws_them_without_toasts_too(cx: &mut TestAppContext) {
    let mut h = harness("mr-system-back", (false, true), cx);
    raise(&mut h, vec![alert(1), alert(2)]);
    wait(&mut h, 20);
    assert_eq!(
        delivered(&mut h).len(),
        2,
        "stay while the window is inactive"
    );
    activate(&mut h);
    wait(&mut h, 9);
    assert_eq!(delivered(&mut h).len(), 2);
    wait(&mut h, 2);
    assert!(delivered(&mut h).is_empty());
}
