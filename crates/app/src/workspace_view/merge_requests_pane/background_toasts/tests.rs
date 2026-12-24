use std::time::Duration;

use workspace_model::FeatureSwitch;

use super::super::close_merge_request_toast;
use super::super::tests::{activate, alert, clear_toasts, open, raise, toasts};
use crate::settings_file;
use crate::workspace_view::tests::PanesHarness;

/// Let `seconds` pass in short steps, as the toasts' own clock ticks.
fn wait(h: &mut PanesHarness, seconds: u64) {
    for _ in 0..seconds * 10 {
        h.cx.executor().advance_clock(Duration::from_millis(100));
        h.cx.run_until_parked();
    }
}

/// Whether a timer waits to hide the toasts.
fn hiding(h: &mut PanesHarness) -> bool {
    let workspace = h.workspace.clone();
    h.cx.update(|_, cx| {
        let toasts = &workspace.read(cx).merge_requests.background_toasts;
        toasts.hide.is_some()
    })
}

#[gpui::test]
fn an_alert_toasts_on_the_open_page_of_an_inactive_window_until_it_was_active_a_while(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = PanesHarness::new("mr-background-page", cx);
    open(&mut h);
    raise(&mut h, vec![alert(1), alert(2)]);
    assert_eq!(toasts(&mut h), 2);
    wait(&mut h, 20);
    assert_eq!(toasts(&mut h), 2, "stay while the window is inactive");
    assert!(!hiding(&mut h), "no timer meanwhile");
    activate(&mut h);
    wait(&mut h, 9);
    assert_eq!(toasts(&mut h), 2);
    wait(&mut h, 2);
    assert_eq!(toasts(&mut h), 0);
}

#[gpui::test]
fn the_summary_of_an_inactive_window_stays_too(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("mr-background-summary", cx);
    raise(&mut h, (1..=4).map(alert).collect());
    wait(&mut h, 20);
    assert_eq!(toasts(&mut h), 1);
    activate(&mut h);
    wait(&mut h, 11);
    assert_eq!(toasts(&mut h), 0);
}

#[gpui::test]
fn leaving_the_window_again_starts_the_wait_over(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("mr-background-left-again", cx);
    raise(&mut h, vec![alert(1)]);
    activate(&mut h);
    wait(&mut h, 6);
    h.cx.deactivate_window();
    assert!(!hiding(&mut h));
    wait(&mut h, 20);
    assert_eq!(toasts(&mut h), 1);
    activate(&mut h);
    wait(&mut h, 9);
    assert_eq!(toasts(&mut h), 1, "the whole wait again");
    wait(&mut h, 2);
    assert_eq!(toasts(&mut h), 0);
}

#[gpui::test]
fn a_newer_toast_raised_while_active_hides_on_its_own_time(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("mr-background-replaced", cx);
    raise(&mut h, vec![alert(1), alert(2)]);
    activate(&mut h);
    wait(&mut h, 7);
    raise(&mut h, vec![alert(1)]);
    assert!(hiding(&mut h), "still for !2's");
    wait(&mut h, 4);
    assert_eq!(toasts(&mut h), 1, "!2's hid, the newer of !1 stays");
    wait(&mut h, 2);
    assert_eq!(toasts(&mut h), 0, "after the usual 5 seconds");
}

#[gpui::test]
fn a_newer_toast_raised_while_the_older_closes_stays_and_hides_as_usual(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = PanesHarness::new("mr-background-closing", cx);
    raise(&mut h, vec![alert(1)]);
    wait(&mut h, 1);
    h.cx.update(|window, cx| close_merge_request_toast((3, 1), window, cx));
    raise(&mut h, vec![alert(1)]);
    wait(&mut h, 20);
    assert_eq!(toasts(&mut h), 1, "the older's close leaves the newer");
    activate(&mut h);
    assert!(hiding(&mut h), "nor forgets it");
    wait(&mut h, 11);
    assert_eq!(toasts(&mut h), 0);
}

#[gpui::test]
fn nothing_waits_once_the_toasts_are_closed(cx: &mut gpui_kit::TestAppContext) {
    let mut h = PanesHarness::new("mr-background-closed", cx);
    h.cx.update(|_, cx| {
        settings_file::update(cx, |settings| {
            settings.system_merge_request_notifications = FeatureSwitch::new(true);
        });
    });
    raise(&mut h, vec![alert(1)]);
    activate(&mut h);
    assert!(hiding(&mut h));
    clear_toasts(&mut h);
    assert!(!hiding(&mut h));
    h.cx.deactivate_window();
    activate(&mut h);
    assert!(!hiding(&mut h), "none up");
}
