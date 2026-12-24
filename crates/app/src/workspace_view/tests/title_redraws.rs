//! A program's title redraws the window only where it shows.

use std::cell::Cell;

use term_core::SessionEvent;

use super::terminal_cache::CacheHarness;
use super::*;

/// How many times the workspace was told to redraw while `change` ran.
pub(in crate::workspace_view) fn redraws(
    h: &mut CacheHarness,
    change: impl FnOnce(&mut CacheHarness),
) -> usize {
    let count = Rc::new(Cell::new(0));
    let counted = count.clone();
    let workspace = h.workspace.clone();
    let _subscription =
        h.cx.update(|_, cx| cx.observe(&workspace, move |_, _| counted.set(counted.get() + 1)));
    change(h);
    h.cx.run_until_parked();
    count.get()
}

pub(in crate::workspace_view) fn set_title(h: &mut CacheHarness, title: &str) {
    let terminal = h.terminal.clone();
    h.cx.update(|_, cx| {
        terminal.update(cx, |view, cx| {
            view.dispatch_test_event(SessionEvent::TitleChanged(Some(title.into())), cx);
        });
    });
}

pub(in crate::workspace_view) fn rename(h: &mut CacheHarness, name: Option<&str>) {
    let workspace = h.workspace.clone();
    h.cx.update(|_, cx| {
        workspace.update(cx, |workspace, _| {
            workspace.tabs[0].meta.custom_name = name.map(str::to_owned);
        });
    });
}

#[gpui::test]
fn a_title_redraws_the_window_only_when_it_changed_and_shows(cx: &mut gpui_kit::TestAppContext) {
    let mut h = CacheHarness::new(cx);
    assert!(redraws(&mut h, |h| set_title(h, "one")) > 0, "a new title");
    assert_eq!(
        redraws(&mut h, |h| set_title(h, "one")),
        0,
        "the same title"
    );
    rename(&mut h, Some("mine"));
    assert_eq!(
        redraws(&mut h, |h| set_title(h, "two")),
        0,
        "the tab shows its own name"
    );
    rename(&mut h, None);
    let workspace = h.workspace.clone();
    let name =
        h.cx.update(|_, cx| WorkspaceView::tab_name(&workspace.read(cx).tabs[0], cx));
    assert_eq!(name, "two", "the title is kept for Reset name");
}

/// The tab search matches titles too, behind a tab's own name.
#[gpui::test]
fn a_renamed_tabs_title_redraws_while_a_search_reads_it(cx: &mut gpui_kit::TestAppContext) {
    let mut h = CacheHarness::new(cx);
    rename(&mut h, Some("mine"));
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.focus_search(window, cx);
        });
    });
    h.cx.simulate_input("two");
    assert!(redraws(&mut h, |h| set_title(h, "two")) > 0);
}
