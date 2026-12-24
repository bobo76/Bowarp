use super::*;

use std::cell::Cell;
use std::fs;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::Focusable;

use crate::file_viewer::{FilePlace, ViewerEvent};
use crate::workspace_view::tests::{PanesHarness, wait_for_exit};
use crate::workspace_view::{RenameOrigin, RenameTarget};

/// `count` tabs, the first selected with the keyboard on its terminal.
pub(in crate::workspace_view) fn harness(
    name: &str,
    count: usize,
    cx: &mut gpui_kit::TestAppContext,
) -> PanesHarness {
    let mut h = PanesHarness::new(name, cx);
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            for _ in 1..count {
                let spec = workspace.tabs[0].spec.clone();
                workspace.open_tab_or_notify(spec, window, cx);
                wait_for_exit(&workspace.active_tab().unwrap().view.read(cx).session);
            }
            workspace.activate(0, window, cx);
        })
    });
    h.cx.run_until_parked();
    h
}

/// Write `name` in the harness folder and show it in tab `index`.
pub(in crate::workspace_view) fn show(h: &mut PanesHarness, index: usize, name: &str) -> PathBuf {
    let file = h.folder.join(name);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "text").unwrap();
    show_path(h, index, file.clone());
    file
}

pub(in crate::workspace_view) fn show_path(h: &mut PanesHarness, index: usize, file: PathBuf) {
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            let id = workspace.tabs[index].id;
            workspace.open_file_in(id, file, FilePlace::default(), window, cx);
        })
    });
    h.cx.run_until_parked();
}

pub(in crate::workspace_view) fn viewer(h: &mut PanesHarness, index: usize) -> Entity<FileViewer> {
    h.workspace.read_with(&h.cx, |workspace, _| {
        let viewer = workspace.tabs[index].viewer.as_ref();
        viewer.expect("the tab has a viewer").view.clone()
    })
}

pub(in crate::workspace_view) fn edit(h: &mut PanesHarness, index: usize) {
    let viewer = viewer(h, index);
    h.cx.update(|window, cx| {
        viewer.update(cx, |viewer, cx| viewer.edit_for_test("edited", window, cx))
    });
    h.cx.run_until_parked();
}

fn focus_editor(h: &mut PanesHarness, index: usize) {
    let viewer = viewer(h, index);
    h.cx.update(|window, cx| {
        viewer.update(cx, |viewer, cx| viewer.focus_editor_for_test(window, cx))
    });
    assert!(editor_focused(h, index));
}

fn editor_focused(h: &mut PanesHarness, index: usize) -> bool {
    let viewer = viewer(h, index);
    h.cx.update(|window, cx| viewer.read(cx).editor_focused_for_test(window, cx))
}

fn terminal_focused(h: &mut PanesHarness) -> bool {
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        let terminal = workspace.read(cx).active_tab().unwrap().view.clone();
        terminal.focus_handle(cx).is_focused(window)
    })
}

/// Which tabs' viewers show a file.
fn open_viewers(h: &mut PanesHarness) -> Vec<bool> {
    h.workspace.read_with(&h.cx, |workspace, cx| {
        let shows = |viewer: &FileViewer| viewer.is_open();
        workspace
            .tabs
            .iter()
            .map(|tab| (tab.viewer.as_ref()).is_some_and(|viewer| shows(viewer.view.read(cx))))
            .collect()
    })
}

pub(in crate::workspace_view) fn toasts(h: &mut PanesHarness) -> usize {
    h.cx.update(|window, cx| window.notifications(cx).len())
}

fn ask_to_delete(h: &mut PanesHarness, path: PathBuf) {
    let explorer = h
        .workspace
        .read_with(&h.cx, |workspace, _| workspace.explorer.clone());
    h.cx.update(|window, cx| {
        explorer.update(cx, |explorer, cx| {
            explorer.confirm_delete_for_test(path, window, cx)
        })
    });
    h.cx.run_until_parked();
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
}

/// Delete `path` through the explorer's confirmation, past the dialog's exit animation.
fn delete(h: &mut PanesHarness, path: PathBuf) {
    ask_to_delete(h, path);
    h.cx.simulate_keystrokes("enter");
    settle(h);
}

pub(in crate::workspace_view) fn settle(h: &mut PanesHarness) {
    h.cx.run_until_parked();
    h.cx.executor().advance_clock(Duration::from_secs(1));
    h.cx.run_until_parked();
}

#[gpui::test]
fn a_deleted_folder_closes_the_viewers_of_its_files_in_every_tab(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = harness("deleted-folder", 4, cx);
    show(&mut h, 0, "sub/deep/a.txt");
    show(&mut h, 1, "sub/deep/a.txt");
    show(&mut h, 2, "sub/clean.txt");
    show(&mut h, 3, "subway/b.txt");
    for index in [0, 1, 3] {
        edit(&mut h, index);
    }

    let folder = h.folder.join("sub");
    delete(&mut h, folder.clone());
    assert!(!folder.exists());
    assert_eq!(open_viewers(&mut h), [false, false, false, true]);
    assert_eq!(toasts(&mut h), 1, "one per file with unsaved edits");
    let other = viewer(&mut h, 3);
    assert!(h.cx.update(|_, cx| other.read(cx).is_dirty()));

    // The tab's viewer opens again.
    show(&mut h, 0, "sub/deep/a.txt");
    assert_eq!(open_viewers(&mut h), [true, false, false, true]);
}

#[gpui::test]
fn deleting_the_file_in_sight_gives_the_keyboard_to_the_terminal(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = harness("deleted-focus", 1, cx);
    let file = show(&mut h, 0, "a.txt");
    focus_editor(&mut h, 0);
    delete(&mut h, file);
    assert_eq!(open_viewers(&mut h), [false]);
    assert!(terminal_focused(&mut h), "also after the dialog's exit");
    assert_eq!(toasts(&mut h), 0, "nothing was lost");
}

#[gpui::test]
fn deleting_a_background_tabs_file_leaves_the_keyboard(cx: &mut gpui_kit::TestAppContext) {
    let mut h = harness("deleted-background", 2, cx);
    show(&mut h, 0, "kept.txt");
    let file = show(&mut h, 1, "a.txt");
    focus_editor(&mut h, 0);
    delete(&mut h, file);
    assert_eq!(open_viewers(&mut h), [true, false]);
    assert!(editor_focused(&mut h, 0));
}

#[gpui::test]
fn a_page_keeps_the_keyboard_when_the_file_under_it_is_deleted(cx: &mut gpui_kit::TestAppContext) {
    let mut h = harness("deleted-page", 1, cx);
    let file = show(&mut h, 0, "a.txt");
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| workspace.open_settings(window, cx))
    });
    h.cx.run_until_parked();
    delete(&mut h, file);
    assert_eq!(open_viewers(&mut h), [false]);
    assert!(h.cx.update(|window, cx| workspace.read(cx).settings.focus().is_focused(window)));
}

/// The harness with a file shown, and an active window: without one no editor gets Blur.
fn naming_harness(name: &str, cx: &mut gpui_kit::TestAppContext) -> (PanesHarness, PathBuf) {
    let mut h = harness(name, 1, cx);
    h.cx.update(|window, _| window.activate_window());
    let file = show(&mut h, 0, "a.txt");
    (h, file)
}

pub(in crate::workspace_view) fn draw(h: &mut PanesHarness) {
    h.cx.run_until_parked();
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    h.cx.run_until_parked();
}

#[gpui::test]
fn a_file_name_being_typed_keeps_the_keyboard(cx: &mut gpui_kit::TestAppContext) {
    let (mut h, file) = naming_harness("deleted-naming-file", cx);
    let other = h.folder.join("other.txt");
    fs::write(&other, "other").unwrap();
    let workspace = h.workspace.clone();
    let explorer = workspace.read_with(&h.cx, |workspace, _| workspace.explorer.clone());
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| workspace.show_explorer(window, cx))
    });
    draw(&mut h);
    h.cx.update(|window, cx| {
        explorer.update(cx, |explorer, cx| {
            explorer.rename_for_test(other.clone(), window, cx)
        })
    });
    draw(&mut h);
    h.cx.simulate_input("half");
    draw(&mut h);

    delete_at_once(&mut h, &file);
    draw(&mut h);
    assert_eq!(open_viewers(&mut h), [false]);
    let typed =
        h.cx.update(|window, cx| explorer.read(cx).typed_name_for_test(window, cx));
    assert!(typed.is_some_and(|name| name.contains("half")));
    assert!(other.exists(), "not renamed");
}

#[gpui::test]
fn a_tab_name_being_typed_keeps_the_keyboard(cx: &mut gpui_kit::TestAppContext) {
    let (mut h, file) = naming_harness("deleted-naming-tab", cx);
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            let target = RenameTarget::Tab(workspace.tabs[0].id);
            workspace.start_rename(target, RenameOrigin::Menu, window, cx);
        })
    });
    draw(&mut h);
    h.cx.simulate_input("half");
    draw(&mut h);

    delete_at_once(&mut h, &file);
    draw(&mut h);
    h.workspace.read_with(&h.cx, |workspace, _| {
        assert!(workspace.renaming.is_some());
        assert_eq!(workspace.tabs[0].meta.custom_name, None);
    });
    assert!(!terminal_focused(&mut h));
}

#[gpui::test]
fn the_tab_search_field_keeps_the_keyboard(cx: &mut gpui_kit::TestAppContext) {
    let (mut h, file) = naming_harness("deleted-searching", cx);
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| workspace.focus_search(window, cx))
    });
    draw(&mut h);
    delete_at_once(&mut h, &file);
    draw(&mut h);
    assert!(h.cx.update(|window, cx| workspace.read(cx).search.has_focus(window, cx)));
}

#[gpui::test]
fn cancelling_a_question_about_a_background_tabs_deleted_file_leaves_the_keyboard(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = harness("deleted-background-question", 2, cx);
    show(&mut h, 0, "kept.txt");
    let file = show(&mut h, 1, "a.txt");
    edit(&mut h, 1);
    focus_editor(&mut h, 0);
    h.set_panes(false);
    assert!(pending(&mut h) == (true, true));
    delete_at_once(&mut h, &file);
    draw(&mut h);
    h.cx.simulate_keystrokes("escape");
    settle(&mut h);
    assert!(pending(&mut h) == (true, false));
    assert_eq!(open_viewers(&mut h), [true, false]);
    assert!(editor_focused(&mut h, 0));

    // Closing the selected tab's viewer still gives the keyboard to the terminal.
    let shown = viewer(&mut h, 0);
    h.cx.update(|_, cx| shown.update(cx, |_, cx| cx.emit(ViewerEvent::Closed)));
    h.cx.run_until_parked();
    assert!(terminal_focused(&mut h));
}

#[gpui::test]
fn an_overwrite_question_about_a_deleted_file_still_ends(cx: &mut gpui_kit::TestAppContext) {
    let mut h = harness("deleted-overwrite", 1, cx);
    for answer in ["enter", "escape"] {
        let file = show(&mut h, 0, "a.txt");
        edit(&mut h, 0);
        focus_editor(&mut h, 0);
        fs::write(&file, "agent").unwrap();
        let failed = save(&mut h);
        h.cx.run_until_parked();
        delete_at_once(&mut h, &file);
        draw(&mut h);
        assert!(!failed.get(), "the question is open");
        h.cx.simulate_keystrokes(answer);
        settle(&mut h);
        assert!(failed.get() && !file.exists());
        assert!(terminal_focused(&mut h));
    }
}

#[gpui::test]
fn only_an_entry_really_gone_closes_its_viewer(cx: &mut gpui_kit::TestAppContext) {
    let mut h = harness("deleted-gone", 1, cx);
    let file = show(&mut h, 0, "a.txt");
    fs::remove_file(&file).unwrap();
    h.cx.run_until_parked();
    assert_eq!(open_viewers(&mut h), [true], "deleted outside the explorer");
    delete(&mut h, file.clone());
    assert_eq!(open_viewers(&mut h), [true], "the deletion failed");
    assert_eq!(toasts(&mut h), 1, "the error");

    let explorer = h
        .workspace
        .read_with(&h.cx, |workspace, _| workspace.explorer.clone());
    h.cx.update(|window, cx| {
        explorer.update(cx, |explorer, cx| {
            explorer.trash_missing_for_test(file, window, cx)
        })
    });
    settle(&mut h);
    assert_eq!(
        open_viewers(&mut h),
        [false],
        "gone before the trash took it"
    );
}

#[gpui::test]
fn a_save_that_has_not_written_yet_does_not_bring_the_deleted_file_back(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = harness("deleted-save", 1, cx);
    // Delete the file one step of the save later each time, until the save writes first.
    for steps in 0.. {
        let file = show(&mut h, 0, "a.txt");
        edit(&mut h, 0);
        let failed = save(&mut h);
        for _ in 0..steps {
            h.cx.executor().tick();
        }
        if fs::read_to_string(&file).unwrap() == "edited" {
            assert!(steps > 1, "the save was caught between its steps");
            return;
        }
        delete_at_once(&mut h, &file);
        settle(&mut h);
        assert!(!file.exists(), "deleted after {steps} steps");
        assert!(failed.get(), "whoever waits for the save is told");
    }
}

/// Start saving the first tab's file. Returns whether the save has failed.
pub(in crate::workspace_view) fn save(h: &mut PanesHarness) -> Rc<Cell<bool>> {
    let viewer = viewer(h, 0);
    let failed = Rc::new(Cell::new(false));
    let told = failed.clone();
    h.cx.update(|window, cx| {
        viewer.update(cx, |viewer, cx| {
            viewer.save_then(window, cx, |_, _, _| {}, move |_| told.set(true))
        })
    });
    failed
}

/// Delete `file` and report it as the explorer does, with nothing else run in between.
fn delete_at_once(h: &mut PanesHarness, file: &Path) {
    fs::remove_file(file).unwrap();
    let (workspace, entry) = (h.workspace.clone(), GoneEntry::for_test(file.into()));
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.close_deleted_viewers(&entry, window, cx)
        })
    });
}

#[gpui::test]
fn a_question_about_a_file_deleted_meanwhile_still_ends(cx: &mut gpui_kit::TestAppContext) {
    // Esc cancels: the editor that had the keyboard is gone, so the terminal takes it.
    let mut h = harness("deleted-question", 1, cx);
    ask_with_the_file_deleted(&mut h);
    assert!(!terminal_focused(&mut h), "the question keeps the keyboard");
    h.cx.simulate_keystrokes("escape");
    settle(&mut h);
    assert!(terminal_focused(&mut h));
    assert!(pending(&mut h) == (true, false));

    // Enter saves: nothing is left to save, so the panes go off as asked.
    let file = ask_with_the_file_deleted(&mut h);
    h.cx.simulate_keystrokes("enter");
    settle(&mut h);
    assert!(pending(&mut h) == (false, false));
    assert!(terminal_focused(&mut h));
    assert!(!file.exists());
}

/// Turn the panes off with unsaved edits, then delete the file while the question is open.
fn ask_with_the_file_deleted(h: &mut PanesHarness) -> PathBuf {
    let file = show(h, 0, "a.txt");
    edit(h, 0);
    focus_editor(h, 0);
    h.set_panes(false);
    assert!(pending(h) == (true, true));
    delete_at_once(h, &file);
    h.cx.run_until_parked();
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    file
}

/// (panes on, the questions for turning them off wait).
fn pending(h: &mut PanesHarness) -> (bool, bool) {
    h.workspace.read_with(&h.cx, |workspace, _| {
        (workspace.file_panes_on, workspace.file_panes_off_pending)
    })
}

#[cfg(unix)]
#[gpui::test]
fn a_file_shown_by_its_real_path_closes_when_deleted_under_a_link(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut h = harness("deleted-link", 1, cx);
    let file = show(&mut h, 0, "real/a.txt");
    show_path(&mut h, 0, file.canonicalize().unwrap());
    let link = h.folder.join("link");
    std::os::unix::fs::symlink(h.folder.join("real"), &link).unwrap();

    delete(&mut h, link.join("a.txt"));
    assert!(!file.exists());
    assert_eq!(open_viewers(&mut h), [false]);

    // Deleting the link itself leaves its target.
    let kept = show(&mut h, 0, "real/b.txt");
    delete(&mut h, link);
    assert!(kept.exists());
    assert_eq!(open_viewers(&mut h), [true]);
}
