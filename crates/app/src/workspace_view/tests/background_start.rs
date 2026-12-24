//! Tabs start their programs off the UI thread: they show at once, and one that can't start
//! goes again.

use gpui_kit::VisualTestContext;
use workspace_model::{SavedItem, SavedKind, SavedLayout, SavedTab};

use super::*;
use crate::terminal_view::test_sessions::{BackgroundStarts, DetachedSessions};

/// A program no start finds.
const MISSING: &str = if cfg!(windows) {
    r"C:\nonexistent\agentws-missing.exe"
} else {
    "/nonexistent/agentws-missing"
};

/// A window with one tab whose program exited; tabs opened from now on start in the background.
fn harness(name: &str, cx: &mut gpui_kit::TestAppContext) -> PanesHarness {
    let mut h = PanesHarness::new(name, cx);
    h.cx.update(|_, cx| cx.set_global(BackgroundStarts));
    h
}

fn missing(h: &PanesHarness) -> LaunchSpec {
    LaunchSpec::new(
        SessionKind::Shell,
        Some(MISSING.into()),
        Vec::new(),
        Some(h.folder.clone()),
    )
}

fn tab_ids(h: &PanesHarness) -> Vec<u64> {
    h.workspace.read_with(&h.cx, |workspace, _| {
        workspace.tabs.iter().map(|tab| tab.id).collect()
    })
}

fn toasts(cx: &mut VisualTestContext) -> usize {
    cx.update(|window, cx| window.notifications(cx).len())
}

fn saved(program: &str, folder: &std::path::Path) -> SavedTab {
    SavedTab {
        kind: SavedKind::Shell,
        program: Some(program.into()),
        args: Vec::new(),
        folder: Some(folder.to_path_buf()),
        last_command: None,
        running_command: None,
        conversation: None,
        meta: TabMeta::default(),
    }
}

fn restore(h: &mut PanesHarness, tabs: Vec<SavedTab>, selected: Option<usize>) -> bool {
    let workspace = h.workspace.clone();
    let state = TabsState {
        layout: SavedLayout {
            pinned: Vec::new(),
            items: tabs.into_iter().map(SavedItem::Tab).collect(),
        },
        selected,
    };
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| workspace.restore(state, window, cx))
    })
}

/// Programs prepared from now on start, and nothing really runs.
fn starts_succeed(h: &mut PanesHarness) {
    h.cx.update(|_, cx| cx.set_global(DetachedSessions));
}

fn open(h: &mut PanesHarness, spec: LaunchSpec) {
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_tab_or_notify(spec, window, cx);
        });
    });
}

fn close(h: &mut PanesHarness, index: usize) {
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| workspace.close_tab(index, window, cx));
    });
}

/// The ids of the restored tabs whose start did not begin.
fn waiting(h: &PanesHarness) -> Vec<u64> {
    h.workspace.read_with(&h.cx, |workspace, _| {
        workspace
            .restoring
            .as_ref()
            .map_or_else(Vec::new, Restoring::waiting_ids)
    })
}

#[gpui::test]
fn a_new_tab_shows_before_its_program_starts(cx: &mut gpui_kit::TestAppContext) {
    let mut h = harness("start-new", cx);
    let before = tab_ids(&h);
    let spec = missing(&h);
    open(&mut h, spec);
    assert_eq!(tab_ids(&h).len(), 2, "the tab shows meanwhile");

    h.cx.run_until_parked();
    assert_eq!(tab_ids(&h), before, "it could not start");
    assert_eq!(toasts(&mut h.cx), 1, "and the reason shows");
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        let view = workspace.read(cx).tabs[0].view.read(cx);
        assert!(
            view.focus_handle.is_focused(window),
            "the tab selected before has the keyboard again"
        );
    });
}

#[gpui::test]
fn a_tab_closed_while_it_starts_reports_nothing(cx: &mut gpui_kit::TestAppContext) {
    let mut h = harness("start-close", cx);
    let before = tab_ids(&h);
    let spec = missing(&h);
    open(&mut h, spec);
    close(&mut h, 1);
    h.cx.run_until_parked();
    assert_eq!(tab_ids(&h), before);
    assert_eq!(toasts(&mut h.cx), 0);
}

#[gpui::test]
fn restored_tabs_show_at_once_and_start_from_the_selected_one(cx: &mut gpui_kit::TestAppContext) {
    let mut h = harness("start-restore", cx);
    let (saves, saved_states) = std::sync::mpsc::channel();
    let workspace = h.workspace.clone();
    workspace.update(&mut h.cx, |workspace, _| {
        workspace.tabs_writer = Rc::new(tabs_file::TabsWriter::for_test(move |state| {
            saves.send(state).unwrap();
        }));
    });
    close(&mut h, 0);
    let closed = saved_states.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(closed.layout.tabs().is_empty());
    starts_succeed(&mut h);
    let folder = h.folder.clone();
    let mut tabs: Vec<_> = (0..4).map(|_| saved("sh", &folder)).collect();
    tabs[1].conversation = Some("kept".into());
    tabs[1].kind = SavedKind::Agent(workspace_model::agents::CLAUDE);

    assert!(restore(&mut h, tabs, Some(2)));
    let ids = tab_ids(&h);
    assert_eq!(ids.len(), 4, "all show before they start");
    assert_eq!(
        waiting(&h),
        [ids[0], ids[1], ids[3]],
        "the selected one is first"
    );
    let state = saved_states.recv_timeout(Duration::from_secs(10)).unwrap();
    let saved_tabs = state.layout.tabs();
    assert_eq!(saved_tabs.len(), 4, "tabs still starting are saved");
    assert!(
        saved_tabs
            .iter()
            .all(|tab| tab.folder.as_ref() == Some(&folder))
    );
    assert_eq!(saved_tabs[1].conversation.as_deref(), Some("kept"));

    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| workspace.activate(3, window, cx));
    });
    assert_eq!(waiting(&h), [ids[0], ids[1]], "selecting a tab starts it");

    h.cx.run_until_parked();
    assert_eq!(tab_ids(&h), ids);
    assert_eq!(toasts(&mut h.cx), 0);
    workspace.read_with(&h.cx, |workspace, cx| {
        assert!(workspace.restoring.is_none());
        assert!(
            workspace
                .tabs
                .iter()
                .all(|tab| !tab.view.read(cx).is_starting())
        );
    });
}

#[gpui::test]
fn restored_tabs_that_cannot_start_go_and_a_shell_opens(cx: &mut gpui_kit::TestAppContext) {
    let mut h = harness("start-restore-fails", cx);
    close(&mut h, 0);
    let folder = h.folder.clone();
    let tabs = vec![saved(MISSING, &folder), saved(MISSING, &folder)];
    assert!(restore(&mut h, tabs, Some(1)));
    let failing = tab_ids(&h);
    assert_eq!(failing.len(), 2);

    // For the shell that opens instead.
    starts_succeed(&mut h);
    h.cx.run_until_parked();
    let left = tab_ids(&h);
    assert_eq!(left.len(), 1);
    assert!(!failing.contains(&left[0]));
    assert_eq!(toasts(&mut h.cx), 1, "one toast names both");
}

#[gpui::test]
fn a_restarted_tab_keeps_its_ended_session_until_the_next_one_runs(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = harness("start-again", cx);
    let workspace = h.workspace.clone();
    let id = tab_ids(&h)[0];
    let view = |h: &PanesHarness| {
        h.workspace
            .read_with(&h.cx, |workspace, _| workspace.tabs[0].view.clone())
    };
    let ended = view(&h);
    let restart = |h: &mut PanesHarness| {
        h.cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| workspace.restart_tab(id, window, cx));
            assert!(!workspace.read(cx).can_restart(id, cx), "one at a time");
        });
        assert_eq!(view(h), ended);
        h.cx.run_until_parked();
    };
    let program = workspace.update(&mut h.cx, |workspace, _| {
        workspace.tabs[0].spec.program.replace(MISSING.into())
    });
    restart(&mut h);
    assert_eq!(view(&h), ended);
    assert_eq!(toasts(&mut h.cx), 1);
    workspace.read_with(&h.cx, |workspace, cx| {
        assert!(workspace.can_restart(id, cx), "it can be tried again");
    });

    workspace.update(&mut h.cx, |workspace, _| {
        workspace.tabs[0].spec.program = program
    });
    starts_succeed(&mut h);
    restart(&mut h);
    assert_ne!(view(&h), ended);
    assert_eq!(tab_ids(&h), [id]);
}

#[gpui::test]
fn a_failed_tab_kept_for_its_unsaved_edits_can_be_restarted(cx: &mut gpui_kit::TestAppContext) {
    let mut h = harness("start-unsaved", cx);
    h.open_dirty_viewer();
    let spec = missing(&h);
    open(&mut h, spec);
    let id = tab_ids(&h)[1];
    // As if the file had been opened beside the tab still starting.
    let workspace = h.workspace.clone();
    workspace.update(&mut h.cx, |workspace, _| {
        workspace.tabs[1].viewer = workspace.tabs[0].viewer.take();
    });
    h.cx.run_until_parked();
    assert!(h.cx.update(|window, cx| window.has_active_dialog(cx)));
    h.cx.simulate_keystrokes("escape");
    h.cx.run_until_parked();

    assert_eq!(tab_ids(&h).len(), 2, "cancelled: the tab stays");
    workspace.read_with(&h.cx, |workspace, cx| {
        assert!(!workspace.tabs[1].view.read(cx).is_starting());
        assert!(workspace.can_restart(id, cx));
    });
}

#[gpui::test]
fn a_retry_that_fails_after_another_tab_opened_says_so(cx: &mut gpui_kit::TestAppContext) {
    let mut h = harness("start-retry", cx);
    close(&mut h, 0);
    let workspace = h.workspace.clone();
    // An agent, which has no fallback shell.
    let mut spec = missing(&h);
    spec.kind = SessionKind::Agent(workspace_model::agents::CLAUDE);
    h.cx.update(|window, cx| {
        workspace.update(cx, |w, cx| w.open_first_tab(spec, window, cx));
    });
    h.cx.run_until_parked();
    assert_eq!(toasts(&mut h.cx), 0, "the empty state says why");

    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.retry_start(window, cx);
            // What another tab opening meanwhile does.
            workspace.forget_empty_state();
        });
    });
    starts_succeed(&mut h);
    let shell = missing(&h);
    open(&mut h, shell);
    h.cx.run_until_parked();
    assert_eq!(tab_ids(&h).len(), 1, "only the other tab is left");
    assert_eq!(toasts(&mut h.cx), 1, "the failed retry is told");
}
