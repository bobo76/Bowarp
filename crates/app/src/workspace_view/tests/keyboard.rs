//! Where the keyboard is after a tab closes, starts again or is renamed.

use super::*;

use gpui_kit::Focusable;
use gpui_kit::component::WindowExt;
use gpui_kit::component::input::Enter;

use term_core::SessionEvent;

use crate::terminal_view::test_sessions::DetachedSessions;

/// `count` tabs, the first selected with the keyboard on its terminal, in an active window
/// (without one no editor gets Blur). Only the first ran a program, which exited.
fn harness(name: &str, count: usize, cx: &mut gpui_kit::TestAppContext) -> PanesHarness {
    let mut h = PanesHarness::new(name, cx);
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        cx.set_global(DetachedSessions);
        window.activate_window();
        workspace.update(cx, |workspace, cx| {
            for _ in 1..count {
                let spec = workspace.tabs[0].spec.clone();
                workspace.open_tab_or_notify(spec, window, cx);
            }
            workspace.activate(0, window, cx);
        })
    });
    draw(&mut h);
    h
}

fn draw(h: &mut PanesHarness) {
    h.cx.run_until_parked();
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    h.cx.run_until_parked();
}

fn press(h: &mut PanesHarness, keys: &str) {
    h.cx.simulate_keystrokes(keys);
    draw(h);
}

fn terminal_focused(h: &mut PanesHarness) -> bool {
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        let terminal = workspace.read(cx).active_tab().unwrap().view.clone();
        terminal.focus_handle(cx).is_focused(window)
    })
}

/// Update the workspace, then draw.
fn change(
    h: &mut PanesHarness,
    change: impl FnOnce(&mut WorkspaceView, &mut Window, &mut Context<WorkspaceView>),
) {
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| workspace.update(cx, |workspace, cx| change(workspace, window, cx)));
    draw(h);
}

fn tab_ids(h: &mut PanesHarness) -> Vec<u64> {
    h.workspace.read_with(&h.cx, |workspace, _| {
        workspace.tabs.iter().map(|tab| tab.id).collect()
    })
}

#[gpui::test]
fn closing_several_tabs_leaves_the_keyboard_to_the_save_question(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = harness("close-several", 4, cx);
    let ids = tab_ids(&mut h);
    let file = h.file.clone();
    let edited = ids[1];
    change(&mut h, move |workspace, window, cx| {
        workspace.open_file_in(edited, file, FilePlace::default(), window, cx);
    });
    change(&mut h, |workspace, window, cx| {
        let viewer = workspace.tabs[1].viewer.as_ref().unwrap().view.clone();
        viewer.update(cx, |viewer, cx| viewer.edit_for_test("edited", window, cx));
        // The selected tab is among those closed after the question opens.
        workspace.activate(2, window, cx);
    });

    let closed = ids[1..].to_vec();
    change(&mut h, move |workspace, window, cx| {
        workspace.close_tabs(closed, window, cx);
    });
    assert_eq!(tab_ids(&mut h), ids[..2]);
    assert!(h.cx.update(|window, cx| window.has_active_dialog(cx)));
    assert!(!terminal_focused(&mut h), "the question has the keyboard");

    press(&mut h, "enter");
    assert_eq!(std::fs::read_to_string(&h.file).unwrap(), "edited");
    assert_eq!(tab_ids(&mut h), ids[..1]);
    h.cx.executor().advance_clock(Duration::from_secs(1));
    draw(&mut h);
    assert!(terminal_focused(&mut h), "once the question is answered");
}

#[gpui::test]
fn closing_a_background_tab_leaves_the_search_the_groups_and_the_keyboard(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = harness("close-background", 3, cx);
    let ids = tab_ids(&mut h);
    let grouped = ids[0];
    change(&mut h, move |workspace, _, _| {
        let group = workspace.layout.new_group_with(grouped, "group").unwrap();
        workspace.layout.group_mut(group).unwrap().collapsed = true;
    });
    change(&mut h, |workspace, window, cx| {
        workspace.focus_search(window, cx)
    });
    h.cx.simulate_input("nothing named so");
    draw(&mut h);

    let closed = ids[2];
    change(&mut h, move |workspace, window, cx| {
        let index = workspace.tab_index(closed).unwrap();
        workspace.close_tab(index, window, cx);
    });
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        let workspace = workspace.read(cx);
        assert_eq!(workspace.tabs.len(), 2);
        assert_eq!(workspace.active_tab().unwrap().id, grouped);
        assert!(!workspace.search.query(cx).is_empty(), "the search stays");
        assert!(workspace.search.has_focus(window, cx));
        let group = workspace.layout.groups().next().unwrap();
        assert!(group.collapsed, "the group stays collapsed");
    });
}

#[gpui::test]
fn a_restarted_tab_takes_the_keyboard_over_from_its_find_bar(cx: &mut gpui_kit::TestAppContext) {
    let mut h = harness("restart-find", 1, cx);
    press(&mut h, "ctrl-shift-f");
    assert!(!terminal_focused(&mut h), "the find bar has the keyboard");
    let id = tab_ids(&mut h)[0];
    change(&mut h, move |workspace, window, cx| {
        workspace.restart_tab(id, window, cx);
    });
    assert!(terminal_focused(&mut h));
}

#[gpui::test]
fn the_palette_gives_the_keyboard_to_a_tab_restarted_under_it(cx: &mut gpui_kit::TestAppContext) {
    let mut h = harness("restart-palette", 1, cx);
    press(&mut h, "ctrl-shift-p");
    assert!(
        h.workspace
            .read_with(&h.cx, |workspace, _| workspace.palette.is_some())
    );
    let id = tab_ids(&mut h)[0];
    change(&mut h, move |workspace, window, cx| {
        workspace.restart_tab(id, window, cx);
    });
    assert!(!terminal_focused(&mut h), "the palette keeps the keyboard");
    press(&mut h, "escape");
    assert!(terminal_focused(&mut h));
}

#[gpui::test]
fn leaving_a_name_editor_without_typing_keeps_the_live_title(cx: &mut gpui_kit::TestAppContext) {
    let mut h = harness("rename-blur", 1, cx);
    let id = tab_ids(&mut h)[0];
    let custom_name = |h: &mut PanesHarness| {
        h.workspace.read_with(&h.cx, |workspace, _| {
            assert!(workspace.renaming.is_none());
            workspace.tabs[0].meta.custom_name.clone()
        })
    };
    let rename = |h: &mut PanesHarness| {
        change(h, move |workspace, window, cx| {
            workspace.start_rename(RenameTarget::Tab(id), RenameOrigin::Menu, window, cx);
        });
    };
    let leave = |h: &mut PanesHarness| {
        change(h, |workspace, window, cx| {
            let terminal = workspace.tabs[0].view.focus_handle(cx);
            window.focus(&terminal, cx);
        });
    };
    rename(&mut h);
    leave(&mut h);
    assert_eq!(custom_name(&mut h), None);

    rename(&mut h);
    h.cx.simulate_input("api");
    leave(&mut h);
    assert_eq!(custom_name(&mut h).as_deref(), Some("api"), "typed: kept");

    // Enter keeps the name shown, typed or not.
    change(&mut h, |workspace, _, _| {
        workspace.tabs[0].meta.reset_name()
    });
    rename(&mut h);
    // Not a key press: a simulated one also types its newline over the selected name.
    h.cx.dispatch_action(Enter {
        secondary: false,
        shift: false,
    });
    draw(&mut h);
    assert!(custom_name(&mut h).is_some());
}

/// Answer the open question with Enter and wait until its dialog gave the keyboard back.
fn answer(h: &mut PanesHarness) {
    assert!(h.cx.update(|window, cx| window.has_active_dialog(cx)));
    press(h, "enter");
    h.cx.executor().advance_clock(Duration::from_millis(500));
    draw(h);
}

#[gpui::test]
fn the_terminal_gets_the_keyboard_after_the_save_question_over_the_editor(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = harness("close-edited", 2, cx);
    let ids = tab_ids(&mut h);
    let (file, edited) = (h.file.clone(), ids[0]);
    change(&mut h, move |workspace, window, cx| {
        workspace.open_file_in(edited, file, FilePlace::default(), window, cx);
    });
    change(&mut h, |workspace, window, cx| {
        let viewer = workspace.tabs[0].viewer.as_ref().unwrap().view.clone();
        viewer.update(cx, |viewer, cx| {
            viewer.edit_for_test("edited", window, cx);
            viewer.focus_editor_for_test(window, cx);
        });
    });
    change(&mut h, |workspace, window, cx| {
        workspace.close_tab(0, window, cx)
    });
    answer(&mut h);
    assert_eq!(tab_ids(&mut h), ids[1..]);
    assert!(terminal_focused(&mut h));
}

#[gpui::test]
fn the_terminal_gets_the_keyboard_after_the_question_about_a_busy_tab(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = harness("close-busy", 2, cx);
    let ids = tab_ids(&mut h);
    change(&mut h, |workspace, _, cx| {
        workspace.tabs[0].view.update(cx, |view, cx| {
            view.revive_for_test();
            let command = SessionEvent::CommandStarted(Some("cargo build".into()));
            view.dispatch_test_event(command, cx);
        });
    });
    change(&mut h, |workspace, window, cx| {
        workspace.close_tab(0, window, cx)
    });
    answer(&mut h);
    assert_eq!(tab_ids(&mut h), ids[1..]);
    assert!(terminal_focused(&mut h));
}
