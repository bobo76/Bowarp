use std::fs;
use std::path::{Path, PathBuf};

use crate::workspace_view::deleted_files::tests::{edit, harness, save, settle, show, viewer};
use crate::workspace_view::tests::PanesHarness;

/// Rename `path` to `name` from the explorer, without waiting for the end.
fn start_rename(h: &mut PanesHarness, path: PathBuf, name: &str) {
    let explorer = h
        .workspace
        .read_with(&h.cx, |workspace, _| workspace.explorer.clone());
    h.cx.update(|window, cx| {
        explorer.update(cx, |explorer, cx| {
            explorer.rename_to_for_test(path, name, window, cx)
        })
    });
}

fn rename(h: &mut PanesHarness, path: PathBuf, name: &str) {
    start_rename(h, path, name);
    settle(h);
}

/// (the file tab `index`'s viewer shows, whether it has unsaved edits).
fn shown(h: &mut PanesHarness, index: usize) -> (Option<PathBuf>, bool) {
    let viewer = viewer(h, index);
    viewer.read_with(&h.cx, |viewer, _| {
        (viewer.path().map(Path::to_path_buf), viewer.is_dirty())
    })
}

#[gpui::test]
fn a_renamed_file_is_saved_under_its_new_name(cx: &mut gpui_kit::TestAppContext) {
    let mut h = harness("renamed-file", 2, cx);
    let file = show(&mut h, 0, "sub/a.txt");
    let other = show(&mut h, 1, "sub/a.txt.bak");
    edit(&mut h, 0);
    rename(&mut h, file.clone(), "b.txt");
    let renamed = file.with_file_name("b.txt");
    assert_eq!(shown(&mut h, 0), (Some(renamed.clone()), true));
    assert_eq!(shown(&mut h, 1), (Some(other), false));
    let watched = viewer(&mut h, 0).read_with(&h.cx, |viewer, _| viewer.watched_for_test());
    assert!(watched.contains(renamed.parent().unwrap()));

    let failed = save(&mut h);
    settle(&mut h);
    assert!(!failed.get());
    assert_eq!(fs::read_to_string(&renamed).unwrap(), "edited");
    assert!(!file.exists(), "the old file does not come back");
    assert_eq!(shown(&mut h, 0), (Some(renamed), false));
}

#[gpui::test]
fn a_renamed_folder_takes_the_files_shown_with_it(cx: &mut gpui_kit::TestAppContext) {
    let mut h = harness("renamed-folder", 3, cx);
    let file = show(&mut h, 0, "sub/deep/a.txt");
    show(&mut h, 1, "sub/clean.txt");
    let other = show(&mut h, 2, "subway/b.txt");
    edit(&mut h, 0);
    let (folder, renamed) = (h.folder.join("sub"), h.folder.join("lib"));
    let _ = fs::remove_dir_all(&renamed);
    rename(&mut h, folder.clone(), "lib");
    assert_eq!(shown(&mut h, 0), (Some(renamed.join("deep/a.txt")), true));
    assert_eq!(shown(&mut h, 1), (Some(renamed.join("clean.txt")), false));
    assert_eq!(shown(&mut h, 2), (Some(other), false));

    save(&mut h);
    settle(&mut h);
    let saved = fs::read_to_string(renamed.join("deep/a.txt")).unwrap();
    assert_eq!(saved, "edited");
    assert!(!file.exists() && !folder.exists());
}

#[gpui::test]
fn a_save_under_way_follows_the_rename(cx: &mut gpui_kit::TestAppContext) {
    let mut h = harness("renamed-save", 1, cx);
    // Rename one step of the save later each time, until the save writes first.
    for steps in 0.. {
        let file = show(&mut h, 0, "a.txt");
        let renamed = file.with_file_name("b.txt");
        let _ = fs::remove_file(&renamed);
        edit(&mut h, 0);
        save(&mut h);
        for _ in 0..steps {
            h.cx.executor().tick();
        }
        let written_first = fs::read_to_string(&file).unwrap() == "edited";
        rename_at_once(&mut h, &file, &renamed);
        settle(&mut h);
        assert!(!file.exists(), "renamed after {steps} steps");
        assert_eq!(fs::read_to_string(&renamed).unwrap(), "edited");
        assert_eq!(shown(&mut h, 0), (Some(renamed), false));
        if written_first {
            assert!(steps > 1, "the save was caught between its steps");
            return;
        }
    }
}

#[gpui::test]
fn a_new_extension_shows_the_file_as_its_new_kind(cx: &mut gpui_kit::TestAppContext) {
    let mut h = harness("renamed-kind", 1, cx);
    let file = h.folder.join("data.txt");
    fs::write(&file, "{\"a\":1}").unwrap();
    crate::workspace_view::deleted_files::tests::show_path(&mut h, 0, file.clone());
    let _ = fs::remove_file(file.with_file_name("data.json"));
    rename(&mut h, file, "data.json");
    let viewer = viewer(&mut h, 0);
    let pretty =
        h.cx.update(|_, cx| viewer.read(cx).rendered_json_for_test(cx));
    assert_eq!(pretty, Some(Ok("{\n  \"a\": 1\n}".to_owned())));
}

/// Rename the file and report it as the explorer does, with nothing else run in between.
fn rename_at_once(h: &mut PanesHarness, from: &Path, to: &Path) {
    use crate::renames::RenamedEntry;

    let entry = RenamedEntry::for_test(from.into(), to.into());
    fs::rename(from, to).unwrap();
    let workspace = h.workspace.clone();
    h.cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.follow_renamed_viewers(&entry, window, cx)
        })
    });
}

#[gpui::test]
fn unsaved_edits_stay_when_the_new_name_is_an_images(cx: &mut gpui_kit::TestAppContext) {
    let mut h = harness("renamed-image", 1, cx);
    let file = show(&mut h, 0, "a.txt");
    let renamed = file.with_file_name("a.png");
    let _ = fs::remove_file(&renamed);
    edit(&mut h, 0);
    rename(&mut h, file, "a.png");
    assert_eq!(shown(&mut h, 0), (Some(renamed.clone()), true));
    let text = |h: &mut PanesHarness| {
        let viewer = viewer(h, 0);
        h.cx.update(|_, cx| viewer.read(cx).text_for_test(cx))
    };
    assert_eq!(text(&mut h).as_deref(), Some("edited"));

    save(&mut h);
    settle(&mut h);
    assert_eq!(fs::read_to_string(&renamed).unwrap(), "edited");
}

/// The rename has moved the file, but the viewer isn't told yet when the save writes.
#[gpui::test(iterations = 40)]
fn a_save_during_the_rename_does_not_bring_the_old_file_back(cx: &mut gpui_kit::TestAppContext) {
    let mut h = harness("renamed-race", 1, cx);
    for steps in 0..6 {
        let file = show(&mut h, 0, "a.txt");
        let renamed = file.with_file_name("b.txt");
        let _ = fs::remove_file(&renamed);
        edit(&mut h, 0);
        start_rename(&mut h, file.clone(), "b.txt");
        for _ in 0..steps {
            h.cx.executor().tick();
        }
        save(&mut h);
        settle(&mut h);
        assert!(!file.exists(), "saved {steps} steps after the rename began");
        assert_eq!(fs::read_to_string(&renamed).unwrap(), "edited");
        assert_eq!(shown(&mut h, 0), (Some(renamed), false));
    }
}
