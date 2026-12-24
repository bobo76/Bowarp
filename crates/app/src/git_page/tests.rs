use super::*;
use workspace_model::git::FileDiff;

#[test]
fn only_index_and_head_count_in_the_git_folder() {
    let git_dir = Path::new("/repo/.git");
    assert!(changes_status(Path::new("/repo/.git/index"), git_dir));
    assert!(changes_status(Path::new("/repo/.git/HEAD"), git_dir));
    assert!(!changes_status(Path::new("/repo/.git/index.lock"), git_dir));
    assert!(!changes_status(Path::new("/repo/.git/logs/HEAD"), git_dir));
    assert!(!changes_status(git_dir, git_dir));
    assert!(changes_status(Path::new("/repo/src/main.rs"), git_dir));
}

#[test]
fn splits_a_path_into_name_and_folder() {
    assert_eq!(split_path("src/git/page.rs"), ("page.rs", "src/git"));
    assert_eq!(split_path("README.md"), ("README.md", ""));
}

#[test]
fn watches_the_git_and_top_folders_and_those_of_changed_files() {
    let root = std::env::temp_dir();
    let repo = RepoEntry {
        root: root.clone(),
        git_dir: root.join(".git"),
        name: "repo".into(),
    };
    let missing = "no-such-folder-for-the-git-page/a.txt";
    let status = RepoStatus {
        files: vec![
            FileStatus {
                path: "top.txt".into(),
                orig_path: None,
                staged: None,
                unstaged: Some(Change::Modified),
                repository: false,
            },
            FileStatus {
                path: missing.into(),
                orig_path: None,
                staged: Some(Change::Deleted),
                unstaged: None,
                repository: false,
            },
        ],
        ..RepoStatus::default()
    };

    let folders = watched_folders(&repo, Some(&status));

    // The top folder holds `top.txt`; a deleted file's folder that is gone isn't watched.
    assert_eq!(folders, HashSet::from([root.clone(), root.join(".git")]));
}

/// A new repository in a temp folder with a local identity; `None` when git is missing.
pub(super) fn temp_repo(name: &str) -> Option<PathBuf> {
    let folder = std::env::temp_dir().join(format!("agentws-git-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(&folder)
            .output()
            .is_ok_and(|output| output.status.success())
    };
    if !git(&["init", "-q", "-b", "main"]) {
        return None;
    }
    assert!(git(&["config", "user.name", "test"]));
    assert!(git(&["config", "user.email", "test@example.com"]));
    std::fs::write(folder.join("note.txt"), "hello\n").unwrap();
    Some(folder)
}

#[gpui::test]
fn lists_and_stages_the_changes_of_a_tab_repository(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::component::Root;
    use gpui_kit::{AppContext, VisualTestContext};
    use std::cell::RefCell;
    use std::rc::Rc;

    let Some(folder) = temp_repo("page") else {
        eprintln!("git not available, skipping");
        return;
    };
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::settings_file::init_in_memory(cx);
    });
    let captured = Rc::new(RefCell::new(None));
    let capture = captured.clone();
    let window = cx.add_window(move |window, cx| {
        let page = cx.new(|cx| GitPage::new(window, cx));
        *capture.borrow_mut() = Some(page.clone());
        Root::new(page, window, cx)
    });
    let page = captured.borrow().clone().unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    let outside = std::env::temp_dir();
    cx.update(|window, cx| {
        page.update(cx, |page, cx| {
            page.show(vec![outside, folder.join(".")], None, window, cx)
        });
    });
    cx.run_until_parked();

    let state = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let page = page.read(cx);
            let status = page.status().expect("status read").clone();
            (
                page.repo_name().map(str::to_string),
                page.rows.clone(),
                status,
            )
        })
    };
    let (name, rows, status) = state(&mut cx);
    let expected_name = folder.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(name, Some(expected_name));
    assert_eq!(status.files[0].unstaged, Some(Change::Untracked));
    assert_eq!(
        rows,
        [
            StatusRow::Header {
                side: DiffSide::Unstaged,
                count: 1
            },
            StatusRow::File {
                side: DiffSide::Unstaged,
                index: 0
            },
        ]
    );

    cx.update(|window, cx| {
        page.update(cx, |page, cx| {
            page.toggle_file(DiffSide::Unstaged, 0, window, cx)
        });
    });
    cx.run_until_parked();
    let (_, rows, status) = state(&mut cx);
    assert_eq!(status.files[0].staged, Some(Change::Added));
    assert_eq!(
        rows[0],
        StatusRow::Header {
            side: DiffSide::Staged,
            count: 1
        }
    );

    cx.update(|window, cx| {
        page.update(cx, |page, cx| {
            page.toggle_group_files(DiffSide::Staged, window, cx)
        });
    });
    cx.run_until_parked();
    let (_, _, status) = state(&mut cx);
    assert_eq!(status.files[0].unstaged, Some(Change::Untracked));
    assert!(!status.has_staged());

    page.update(&mut cx, |page, cx| page.hide(cx));
    assert!(page.read_with(&cx, |page, _| page.watcher.wanted().is_empty()));
    let _ = std::fs::remove_dir_all(&folder);
}

#[gpui::test]
fn a_change_asked_before_another_repository_shows_stays_in_its_own(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::component::Root;
    use gpui_kit::{AppContext, VisualTestContext};
    use std::cell::RefCell;
    use std::rc::Rc;

    // Two repositories with the same untracked `note.txt`, as two worktrees would have.
    let (Some(first), Some(second)) = (temp_repo("first"), temp_repo("second")) else {
        eprintln!("git not available, skipping");
        return;
    };
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::settings_file::init_in_memory(cx);
    });
    let captured = Rc::new(RefCell::new(None));
    let capture = captured.clone();
    let window = cx.add_window(move |window, cx| {
        let page = cx.new(|cx| GitPage::new(window, cx));
        *capture.borrow_mut() = Some(page.clone());
        Root::new(page, window, cx)
    });
    let page = captured.borrow().clone().unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    let folders = vec![first.clone(), second.clone()];
    cx.update(|window, cx| page.update(cx, |page, cx| page.show(folders, None, window, cx)));
    cx.run_until_parked();

    // Picking the second repository starts reading it; Space on the first one's file, still
    // listed, is asked before that read ends.
    cx.update(|window, cx| {
        page.update(cx, |page, cx| {
            let second = page.repos[1].clone();
            page.enqueue(Op::Choose(second), window, cx);
            assert!(page.running);
            page.toggle_file(DiffSide::Unstaged, 0, window, cx);
        })
    });
    cx.run_until_parked();

    let shown = cx.update(|_, cx| page.read(cx).repo.clone().unwrap().name);
    assert_eq!(shown, second.file_name().unwrap().to_string_lossy());
    let note = |folder: &Path| git::read_status(folder).unwrap().files[0].clone();
    assert_eq!(note(&first).staged, Some(Change::Added));
    assert_eq!(note(&second).staged, None);
    assert_eq!(note(&second).unstaged, Some(Change::Untracked));

    page.update(&mut cx, |page, cx| page.hide(cx));
    let _ = std::fs::remove_dir_all(&first);
    let _ = std::fs::remove_dir_all(&second);
}

/// Run git in `folder` with a local identity; panics when it fails.
pub(super) fn run_git(folder: &Path, args: &[&str]) {
    let output = std::process::Command::new("git")
        .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
        .args(args)
        .current_dir(folder)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

/// The shown diff: its side, path and result.
type Shown = Option<(DiffSide, String, Result<FileDiff, String>)>;

#[gpui::test]
fn shows_the_diff_of_the_selected_file(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::component::Root;
    use gpui_kit::{AppContext, VisualTestContext};
    use std::cell::RefCell;
    use std::rc::Rc;
    use workspace_model::git::LineKind;

    let Some(folder) = temp_repo("diff") else {
        eprintln!("git not available, skipping");
        return;
    };
    std::fs::write(folder.join("mode.sh"), "x\n").unwrap();
    std::fs::write(folder.join("bin.dat"), b"a\0b").unwrap();
    run_git(&folder, &["add", "."]);
    run_git(&folder, &["commit", "-q", "-m", "first"]);
    std::fs::write(folder.join("note.txt"), "hello\nworld\n").unwrap();
    std::fs::write(folder.join("bin.dat"), b"a\0c").unwrap();
    std::fs::write(folder.join("new.txt"), "one\ntwo\n").unwrap();
    run_git(&folder, &["update-index", "--chmod=+x", "mode.sh"]);

    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::settings_file::init_in_memory(cx);
        init(cx);
    });
    let captured = Rc::new(RefCell::new(None));
    let capture = captured.clone();
    let window = cx.add_window(move |window, cx| {
        let page = cx.new(|cx| GitPage::new(window, cx));
        *capture.borrow_mut() = Some(page.clone());
        Root::new(page, window, cx)
    });
    let page = captured.borrow().clone().unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.update(|window, cx| {
        page.update(cx, |page, cx| {
            page.show(vec![folder.clone()], None, window, cx)
        });
    });
    cx.run_until_parked();

    let select = |cx: &mut VisualTestContext, files: &[(DiffSide, &str)]| {
        cx.update(|window, cx| {
            page.update(cx, |page, cx| {
                for (side, path) in files {
                    page.select((*side, path.to_string()), window, cx);
                }
            })
        });
        cx.run_until_parked();
    };
    let shown = |cx: &mut VisualTestContext| -> Shown {
        cx.update(|_, cx| {
            let diff = page.read(cx).diff.as_ref()?;
            Some((diff.side(), diff.path().to_string(), diff.result().clone()))
        })
    };
    let lines = |shown: Shown| -> Vec<(LineKind, String)> {
        let Some((_, _, Ok(FileDiff::Text(diff)))) = shown else {
            panic!("not a text diff: {shown:?}");
        };
        diff.hunks
            .iter()
            .flat_map(|hunk| &hunk.lines)
            .map(|line| (line.kind, line.text().into_owned()))
            .collect()
    };
    assert!(shown(&mut cx).is_none());

    // 1. A modified file shows its unstaged diff.
    select(&mut cx, &[(DiffSide::Unstaged, "note.txt")]);
    let diff = shown(&mut cx);
    assert_eq!(
        diff.as_ref().map(|(side, path, _)| (*side, path.as_str())),
        Some((DiffSide::Unstaged, "note.txt"))
    );
    assert_eq!(
        lines(diff),
        [
            (LineKind::Context, "hello".to_string()),
            (LineKind::Added, "world".to_string())
        ]
    );
    cx.update(|window, cx| window.draw(cx).clear(cx));
    // `debug_bounds` needs debug assertions: release test runs skip the drawn checks.
    if cfg!(debug_assertions) {
        assert!(cx.debug_bounds("git-diff").is_some());
        assert!(cx.debug_bounds("git-diff-hunk-0").is_some());
    }

    // 2. Staged, the file leaves the selection to the row at its place; selected in the
    // Staged group, it shows its staged diff.
    let index = cx.update(|_, cx| {
        let status = page.read(cx).status().unwrap().clone();
        status
            .files
            .iter()
            .position(|f| f.path == "note.txt")
            .unwrap()
    });
    cx.update(|window, cx| {
        page.update(cx, |page, cx| {
            page.toggle_file(DiffSide::Unstaged, index, window, cx)
        });
    });
    cx.run_until_parked();
    let (selected, diff) = cx.update(|_, cx| {
        let page = page.read(cx);
        let diff = page.diff.as_ref().map(|d| (d.side(), d.path().to_string()));
        (page.selected.clone(), diff)
    });
    assert_ne!(selected, Some((DiffSide::Unstaged, "note.txt".to_string())));
    assert_eq!(diff, selected);
    select(&mut cx, &[(DiffSide::Staged, "note.txt")]);
    let diff = shown(&mut cx);
    assert_eq!(
        diff.as_ref().map(|(side, ..)| *side),
        Some(DiffSide::Staged)
    );
    assert_eq!(lines(diff)[1], (LineKind::Added, "world".to_string()));

    // 3. An untracked file shows as all added.
    select(&mut cx, &[(DiffSide::Unstaged, "new.txt")]);
    assert_eq!(
        lines(shown(&mut cx)),
        [
            (LineKind::Added, "one".to_string()),
            (LineKind::Added, "two".to_string())
        ]
    );

    // 4. A binary file and a mode-only change.
    select(&mut cx, &[(DiffSide::Unstaged, "bin.dat")]);
    assert!(matches!(shown(&mut cx), Some((_, _, Ok(FileDiff::Binary)))));
    select(&mut cx, &[(DiffSide::Staged, "mode.sh")]);
    let message = cx.update(|_, cx| page.read(cx).diff.as_ref().unwrap().message());
    assert_eq!(
        message.as_deref(),
        Some("No changes in the content (mode or rename only).")
    );

    // 5. Two files selected in a row: only the second's diff shows.
    select(
        &mut cx,
        &[
            (DiffSide::Unstaged, "bin.dat"),
            (DiffSide::Unstaged, "new.txt"),
        ],
    );
    let diff = shown(&mut cx);
    assert_eq!(diff.map(|(_, path, _)| path), Some("new.txt".to_string()));

    // Tab moves the keyboard into the diff, Escape back to the list.
    let focus = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let page = page.read(cx);
            (
                page.focus.is_focused(window),
                page.diff_focus.is_focused(window),
            )
        })
    };
    cx.update(|window, cx| window.focus(&page.read(cx).focus.clone(), cx));
    cx.simulate_keystrokes("tab");
    assert_eq!(focus(&mut cx), (false, true));
    cx.simulate_keystrokes("pagedown home escape");
    assert_eq!(focus(&mut cx), (true, false));
    // Shift+Tab goes back from the list to the commit message, then around to the diff.
    cx.simulate_keystrokes("shift-tab shift-tab");
    assert_eq!(focus(&mut cx), (false, true));
    cx.simulate_keystrokes("shift-tab");
    assert_eq!(focus(&mut cx), (true, false));

    page.update(&mut cx, |page, cx| page.hide(cx));
    let _ = std::fs::remove_dir_all(&folder);
}

#[gpui::test]
fn the_diff_highlights_changed_words_and_follows_the_highlight_setting(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::component::Root;
    use gpui_kit::{AppContext, VisualTestContext};
    use std::cell::RefCell;
    use std::rc::Rc;
    use workspace_model::git::{DiffHighlight, LineRef};

    let Some(folder) = temp_repo("word-diff") else {
        eprintln!("git not available, skipping");
        return;
    };
    std::fs::write(folder.join("note.txt"), "let scrub = 1;\n").unwrap();
    run_git(&folder, &["add", "."]);
    run_git(&folder, &["commit", "-q", "-m", "first"]);
    std::fs::write(folder.join("note.txt"), "let scrub_one = 1;\n").unwrap();

    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::settings_file::init_in_memory(cx);
        init(cx);
    });
    let captured = Rc::new(RefCell::new(None));
    let capture = captured.clone();
    let window = cx.add_window(move |window, cx| {
        let page = cx.new(|cx| GitPage::new(window, cx));
        *capture.borrow_mut() = Some(page.clone());
        Root::new(page, window, cx)
    });
    let page = captured.borrow().clone().unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.update(|window, cx| {
        page.update(cx, |page, cx| {
            page.show(vec![folder.clone()], None, window, cx);
            page.select((DiffSide::Unstaged, "note.txt".into()), window, cx);
        });
    });
    cx.run_until_parked();

    // The highlight it was read with, and the changed text of the removed and added lines.
    let changed = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let diff = page.read(cx).diff.as_ref().expect("a diff shows");
            let text = diff.text().expect("a text diff");
            let parts = [0, 1].map(|line| {
                let line = LineRef { hunk: 0, line };
                let shown = text.line(line).unwrap().display_text(diff_view::TAB_WIDTH);
                diff.changed_text()
                    .ranges(line)
                    .iter()
                    .map(|range| shown[range.clone()].to_owned())
                    .collect::<Vec<_>>()
            });
            (diff.highlight(), parts)
        })
    };
    let (highlight, [removed, added]) = changed(&mut cx);
    assert_eq!(highlight, DiffHighlight::Words);
    assert_eq!(removed, ["scrub"]);
    assert_eq!(added, ["scrub_one"]);

    cx.update(|_, cx| {
        crate::settings_file::update(cx, |settings| {
            settings.git_diff_highlight = DiffHighlight::Characters;
        });
    });
    cx.run_until_parked();
    let (highlight, [removed, added]) = changed(&mut cx);
    assert_eq!(highlight, DiffHighlight::Characters, "read again");
    assert!(removed.is_empty(), "{removed:?}");
    assert_eq!(added, ["_one"]);
    let _ = std::fs::remove_dir_all(&folder);
}

#[gpui::test]
fn a_commit_keeps_the_selected_unstaged_file(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::component::Root;
    use gpui_kit::{AppContext, VisualTestContext};
    use std::cell::RefCell;
    use std::rc::Rc;

    let Some(folder) = temp_repo("commit-selected") else {
        eprintln!("git not available, skipping");
        return;
    };
    run_git(&folder, &["add", "note.txt"]);
    run_git(&folder, &["commit", "-q", "-m", "first"]);
    std::fs::write(folder.join("a.txt"), "a\n").unwrap();
    std::fs::write(folder.join("b.txt"), "b\n").unwrap();
    run_git(&folder, &["add", "a.txt"]);

    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::settings_file::init_in_memory(cx);
        init(cx);
    });
    let captured = Rc::new(RefCell::new(None));
    let capture = captured.clone();
    let window = cx.add_window(move |window, cx| {
        let page = cx.new(|cx| GitPage::new(window, cx));
        *capture.borrow_mut() = Some(page.clone());
        Root::new(page, window, cx)
    });
    let page = captured.borrow().clone().unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    let folders = vec![folder.clone()];
    cx.update(|window, cx| page.update(cx, |page, cx| page.show(folders, None, window, cx)));
    cx.run_until_parked();

    // The selected file is the status's second; the commit leaves it the only one, so the old
    // rows index past the new status.
    let b = (DiffSide::Unstaged, "b.txt".to_string());
    cx.update(|window, cx| page.update(cx, |page, cx| page.select(b.clone(), window, cx)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        page.update(cx, |page, cx| {
            let target = page.target().unwrap();
            page.committing = true;
            page.enqueue(Op::Commit(target, "add a".to_string()), window, cx);
        })
    });
    cx.run_until_parked();

    let (rows, selected) = cx.update(|_, cx| {
        let page = page.read(cx);
        (page.rows.clone(), page.selected.clone())
    });
    assert_eq!(
        rows,
        [
            StatusRow::Header {
                side: DiffSide::Unstaged,
                count: 1
            },
            StatusRow::File {
                side: DiffSide::Unstaged,
                index: 0
            },
        ]
    );
    assert_eq!(selected, Some(b));

    page.update(&mut cx, |page, cx| page.hide(cx));
    let _ = std::fs::remove_dir_all(&folder);
}

#[gpui::test]
fn shows_the_selected_tabs_repository_when_given_else_keeps_the_shown_one(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::component::Root;
    use gpui_kit::{AppContext, VisualTestContext};
    use std::cell::RefCell;
    use std::rc::Rc;

    let (Some(first), Some(second)) = (temp_repo("pick-first"), temp_repo("pick-second")) else {
        eprintln!("git not available, skipping");
        return;
    };
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::settings_file::init_in_memory(cx);
    });
    let captured = Rc::new(RefCell::new(None));
    let capture = captured.clone();
    let window = cx.add_window(move |window, cx| {
        let page = cx.new(|cx| GitPage::new(window, cx));
        *capture.borrow_mut() = Some(page.clone());
        Root::new(page, window, cx)
    });
    let page = captured.borrow().clone().unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    let name = |folder: &Path| folder.file_name().unwrap().to_string_lossy().into_owned();
    let mut show = |selected: Option<PathBuf>| {
        let folders = vec![first.clone(), second.clone()];
        cx.update(|window, cx| {
            page.update(cx, |page, cx| page.show(folders, selected, window, cx))
        });
        cx.run_until_parked();
        cx.update(|_, cx| page.read(cx).repo_name().map(str::to_string))
    };

    assert_eq!(show(None), Some(name(&first)));
    assert_eq!(show(Some(second.join("."))), Some(name(&second)));
    // Coming back without a selected folder (the sidebar row) keeps the one shown.
    assert_eq!(show(None), Some(name(&second)));
    // A selected folder outside any repository keeps it too.
    assert_eq!(show(Some(std::env::temp_dir())), Some(name(&second)));
}

#[gpui::test]
fn the_list_keys_stage_unstage_and_discard_after_a_confirmation(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::component::{Root, WindowExt};
    use gpui_kit::{AppContext, VisualTestContext};
    use std::cell::RefCell;
    use std::rc::Rc;

    let Some(folder) = temp_repo("discard") else {
        eprintln!("git not available, skipping");
        return;
    };
    run_git(&folder, &["add", "note.txt"]);
    run_git(&folder, &["commit", "-q", "-m", "first"]);
    std::fs::write(folder.join("note.txt"), "edited\n").unwrap();
    std::fs::write(folder.join("new.txt"), "new\n").unwrap();

    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::settings_file::init_in_memory(cx);
        init(cx);
    });
    let captured = Rc::new(RefCell::new(None));
    let capture = captured.clone();
    let window = cx.add_window(move |window, cx| {
        let page = cx.new(|cx| GitPage::new(window, cx));
        *capture.borrow_mut() = Some(page.clone());
        Root::new(page, window, cx)
    });
    let page = captured.borrow().clone().unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    let folders = vec![folder.clone()];
    cx.update(|window, cx| page.update(cx, |page, cx| page.show(folders, None, window, cx)));
    cx.run_until_parked();
    let select = |cx: &mut VisualTestContext, side: DiffSide, path: &str| {
        let file = (side, path.to_string());
        cx.update(|window, cx| {
            page.update(cx, |page, cx| {
                window.focus(&page.focus, cx);
                page.select(file, window, cx);
            })
        });
        cx.run_until_parked();
    };
    let staged = |cx: &mut VisualTestContext, path: &str| {
        cx.update(|_, cx| {
            let status = page.read(cx).status().unwrap().clone();
            status
                .files_on(DiffSide::Staged)
                .any(|file| file.path == path)
        })
    };
    let dialog = |cx: &mut VisualTestContext| cx.update(|window, cx| window.has_active_dialog(cx));

    // S stages, U unstages; S on a staged file does nothing.
    select(&mut cx, DiffSide::Unstaged, "new.txt");
    cx.simulate_keystrokes("s");
    cx.run_until_parked();
    assert!(staged(&mut cx, "new.txt"));
    select(&mut cx, DiffSide::Staged, "new.txt");
    cx.simulate_keystrokes("s");
    cx.run_until_parked();
    assert!(staged(&mut cx, "new.txt"));
    cx.simulate_keystrokes("u");
    cx.run_until_parked();
    assert!(!staged(&mut cx, "new.txt"));

    // R asks first; Esc keeps the change.
    select(&mut cx, DiffSide::Unstaged, "note.txt");
    cx.simulate_keystrokes("r");
    cx.run_until_parked();
    assert!(dialog(&mut cx), "discarding asks first");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!dialog(&mut cx));
    // Trimmed: git may check the file out with CRLF (`core.autocrlf` on Windows).
    let note = || {
        let text = std::fs::read_to_string(folder.join("note.txt")).unwrap();
        text.trim_end().to_string()
    };
    assert_eq!(note(), "edited");

    // Confirmed, the file is back to its committed content.
    cx.simulate_keystrokes("r");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(note(), "hello");
    assert!(folder.join("new.txt").exists());

    // Discard all deletes the untracked file.
    cx.update(|window, cx| page.update(cx, |page, cx| page.confirm_discard_all(window, cx)));
    cx.run_until_parked();
    assert!(dialog(&mut cx));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(!folder.join("new.txt").exists());
    assert!(cx.update(|_, cx| page.read(cx).rows.is_empty()));

    page.update(&mut cx, |page, cx| page.hide(cx));
    let _ = std::fs::remove_dir_all(&folder);
}

#[gpui::test]
fn dragging_the_list_edge_resizes_it_and_saves_once_on_release(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::component::Root;
    use gpui_kit::{AppContext, Modifiers, MouseButton, VisualTestContext, point};
    use std::cell::RefCell;
    use workspace_model::pane_width::DEFAULT_GIT_LIST_WIDTH;

    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::settings_file::init_in_memory(cx);
    });
    let captured = Rc::new(RefCell::new(None));
    let capture = captured.clone();
    let window = cx.add_window(move |window, cx| {
        let page = cx.new(|cx| GitPage::new(window, cx));
        *capture.borrow_mut() = Some(page.clone());
        Root::new(page, window, cx)
    });
    let page = captured.borrow().clone().unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    let saved = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| crate::settings_file::settings(cx).git_list_width.get())
    };
    let shown = |cx: &mut VisualTestContext| cx.update(|_, cx| page.read(cx).list_width(cx).get());

    let saves = Rc::new(std::cell::Cell::new(0));
    let count = saves.clone();
    cx.update(|_, cx| {
        cx.observe_global::<crate::settings_file::AppSettings>(move |_| count.set(count.get() + 1))
            .detach()
    });
    let at = |x: f32| point(px(x), px(200.));

    // The strip is the list's last 6 px, under the header.
    let edge = DEFAULT_GIT_LIST_WIDTH - 3.;
    cx.simulate_mouse_down(at(edge), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(at(edge + 40.), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(at(edge + 80.), MouseButton::Left, Modifiers::none());
    // The edge follows the pointer, in memory only while dragged.
    let dragged = edge + 80.;
    assert_eq!(shown(&mut cx), dragged);
    assert_eq!(saved(&mut cx), DEFAULT_GIT_LIST_WIDTH);
    cx.simulate_mouse_up(at(dragged), MouseButton::Left, Modifiers::none());
    assert_eq!(saved(&mut cx), dragged);
    assert_eq!(saves.get(), 1, "one write on release");

    // A double-click on the strip, now at its new place, gives the default back.
    let edge = dragged - 3.;
    cx.simulate_event(gpui_kit::MouseDownEvent {
        position: at(edge),
        button: MouseButton::Left,
        modifiers: Modifiers::none(),
        click_count: 2,
        first_mouse: false,
    });
    assert_eq!(saved(&mut cx), DEFAULT_GIT_LIST_WIDTH);
    assert_eq!(shown(&mut cx), DEFAULT_GIT_LIST_WIDTH);
}

#[gpui::test]
fn hiding_the_page_mid_drag_saves_the_dragged_width(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::component::Root;
    use gpui_kit::{AppContext, Modifiers, MouseButton, VisualTestContext, point};
    use std::cell::RefCell;
    use workspace_model::pane_width::DEFAULT_GIT_LIST_WIDTH;

    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::settings_file::init_in_memory(cx);
    });
    let captured = Rc::new(RefCell::new(None));
    let capture = captured.clone();
    let window = cx.add_window(move |window, cx| {
        let page = cx.new(|cx| GitPage::new(window, cx));
        *capture.borrow_mut() = Some(page.clone());
        Root::new(page, window, cx)
    });
    let page = captured.borrow().clone().unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    let saved = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| crate::settings_file::settings(cx).git_list_width.get())
    };

    let edge = DEFAULT_GIT_LIST_WIDTH - 3.;
    let at = |x: f32| point(px(x), px(200.));
    cx.simulate_mouse_down(at(edge), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(at(edge + 30.), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(at(edge + 60.), MouseButton::Left, Modifiers::none());
    assert_eq!(saved(&mut cx), DEFAULT_GIT_LIST_WIDTH);

    // Ctrl+Shift+G hides the page: the release will never reach it.
    page.update(&mut cx, |page, cx| page.hide(cx));
    assert_eq!(saved(&mut cx), edge + 60.);
}

#[gpui::test]
fn long_file_names_leave_the_row_buttons_in_reach(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::component::Root;
    use gpui_kit::{AppContext, VisualTestContext, size};
    use std::cell::RefCell;

    let Some(folder) = temp_repo("long-names") else {
        eprintln!("git not available, skipping");
        return;
    };
    let long = "a-very-long-file-name-that-never-fits-in-the-list-of-changes-at-all.txt";
    let deep = "some/deeply/nested/folder/with/many/levels/and-a-long-file-name-too.rs";
    std::fs::create_dir_all(folder.join("some/deeply/nested/folder/with/many/levels")).unwrap();
    for path in [long, deep] {
        std::fs::write(folder.join(path), "one\n").unwrap();
    }
    run_git(&folder, &["add", "."]);
    run_git(&folder, &["commit", "-q", "-m", "first"]);
    for path in [long, deep] {
        std::fs::write(folder.join(path), "two\n").unwrap();
    }
    run_git(
        &folder,
        &[
            "mv",
            "note.txt",
            "a-renamed-note-with-a-very-long-name-as-well.txt",
        ],
    );

    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::settings_file::init_in_memory(cx);
    });
    let captured = Rc::new(RefCell::new(None));
    let capture = captured.clone();
    let window = cx.add_window(move |window, cx| {
        let page = cx.new(|cx| GitPage::new(window, cx));
        *capture.borrow_mut() = Some(page.clone());
        Root::new(page, window, cx)
    });
    let page = captured.borrow().clone().unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.update(|window, cx| {
        page.update(cx, |page, cx| {
            page.show(vec![folder.clone()], None, window, cx)
        });
    });
    cx.run_until_parked();
    let rows = cx.update(|_, cx| page.read(cx).rows.clone());
    let file_rows: Vec<usize> = (0..rows.len())
        .filter(|&row| matches!(rows[row], StatusRow::File { .. }))
        .collect();
    assert_eq!(file_rows.len(), 3, "{rows:?}");

    // (window width, saved list width): the list's whole range, and the smallest page (720 px
    // window less the 240 px sidebar), where a wide saved list is squeezed to its minimum.
    for (window_width, list_width) in [(1400., 170.), (1400., 340.), (1400., 680.), (480., 680.)] {
        cx.simulate_resize(size(px(window_width), px(800.)));
        cx.update(|_, cx| {
            crate::settings_file::save_layout(cx, |settings| {
                settings.git_list_width = GitListWidth::new(list_width)
            })
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        // `debug_bounds` needs debug assertions: release test runs skip the drawn checks.
        if !cfg!(debug_assertions) {
            continue;
        }
        let list = cx.debug_bounds("git-list").unwrap();
        for row in &file_rows {
            // `debug_bounds` takes a `&'static str`.
            let mut bounds = |name: &str| {
                let selector = format!("git-file-{name}-{row}").leak();
                cx.debug_bounds(selector).unwrap()
            };
            let (path, buttons, letter) = (bounds("path"), bounds("buttons"), bounds("letter"));
            let case = format!("row {row}, window {window_width}, list {list_width}");
            assert!(buttons.size.width > px(0.), "{case}");
            assert!(
                path.size.width > px(20.),
                "{case}: the name has no room: {path:?}"
            );
            assert!(
                path.right() <= buttons.left(),
                "{case}: {path:?} {buttons:?}"
            );
            assert!(buttons.right() <= letter.left(), "{case}");
            // Clear of the list's resize strip, which takes the presses on its last 6 px.
            let reach = list.right() - px(crate::divider_drag::DIVIDER_WIDTH);
            assert!(letter.right() <= reach, "{case}: {letter:?} {list:?}");
            assert_eq!(letter.size.width, px(CHANGE_LETTER_WIDTH), "{case}");
        }
    }
}

#[gpui::test]
fn the_diff_scroll_bars_scroll_a_long_file_both_ways(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::component::Root;
    use gpui_kit::{
        AppContext, Modifiers, MouseButton, Pixels, Point, ScrollDelta, ScrollEvent,
        VisualTestContext, point, size,
    };
    use std::cell::RefCell;
    use std::rc::Rc;

    let Some(folder) = temp_repo("scrollbars") else {
        eprintln!("git not available, skipping");
        return;
    };
    let lines = |long: &str| {
        (0..200)
            .map(|n| format!("line {n}{long}\n"))
            .collect::<String>()
    };
    std::fs::write(folder.join("long.txt"), lines("")).unwrap();
    run_git(&folder, &["add", "."]);
    run_git(&folder, &["commit", "-q", "-m", "first"]);
    std::fs::write(folder.join("long.txt"), lines(&" wide".repeat(400))).unwrap();
    std::fs::write(folder.join("note.txt"), "hello\nworld\n").unwrap();

    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::settings_file::init_in_memory(cx);
    });
    let captured = Rc::new(RefCell::new(None));
    let capture = captured.clone();
    let window = cx.add_window(move |window, cx| {
        let page = cx.new(|cx| GitPage::new(window, cx));
        *capture.borrow_mut() = Some(page.clone());
        Root::new(page, window, cx)
    });
    let page = captured.borrow().clone().unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.simulate_resize(size(px(1000.), px(600.)));
    cx.update(|window, cx| {
        page.update(cx, |page, cx| {
            page.show(vec![folder.clone()], None, window, cx);
            page.select((DiffSide::Unstaged, "long.txt".into()), window, cx);
        });
    });
    cx.run_until_parked();
    let scroll = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.update(|_, cx| {
            let state = page.read(cx).diff_scroll.0.borrow();
            let handle = &state.base_handle;
            (handle.offset(), handle.max_offset(), handle.bounds())
        })
    };
    let (offset, max, list) = scroll(&mut cx);
    assert_eq!(offset, point(px(0.), px(0.)));
    assert!(max.x > px(0.) && max.y > px(0.), "{max:?}");
    let no_modifiers = Modifiers::default();
    let drag = |cx: &mut VisualTestContext, from: Point<Pixels>, by: Point<Pixels>| {
        cx.simulate_mouse_move(from, None, no_modifiers);
        cx.simulate_mouse_down(from, MouseButton::Left, no_modifiers);
        cx.simulate_mouse_move(from + by, MouseButton::Left, no_modifiers);
        cx.simulate_mouse_up(from + by, MouseButton::Left, no_modifiers);
    };

    // 1. The bottom bar's thumb, at the left, drags the rows sideways; the right bar's thumb,
    // at the top, drags them up.
    let bottom_thumb = point(list.left() + px(20.), list.bottom() - px(8.));
    drag(&mut cx, bottom_thumb, point(px(100.), px(0.)));
    let (offset, _, _) = scroll(&mut cx);
    assert!(offset.x < px(0.) && offset.y == px(0.), "{offset:?}");
    let right_thumb = point(list.right() - px(8.), list.top() + px(20.));
    drag(&mut cx, right_thumb, point(px(0.), px(100.)));
    let (dragged, _, _) = scroll(&mut cx);
    assert!(dragged.y < px(0.) && dragged.x == offset.x, "{dragged:?}");
    // The bars took the presses: the changed lines under them aren't selected.
    assert!(cx.update(|_, cx| page.read(cx).lines.selected().is_empty()));

    // 2. A sideways wheel or trackpad scroll (as the platform sends Shift+wheel) scrolls back.
    cx.simulate_event(ScrollEvent {
        position: list.center(),
        delta: ScrollDelta::Lines(point(3., 0.)),
        ..ScrollEvent::default()
    });
    let (wheeled, _, _) = scroll(&mut cx);
    assert!(
        wheeled.x > dragged.x && wheeled.y == dragged.y,
        "{wheeled:?}"
    );

    // 3. Another file starts at the top-left corner.
    cx.update(|window, cx| {
        page.update(cx, |page, cx| {
            page.select((DiffSide::Unstaged, "note.txt".into()), window, cx)
        });
    });
    cx.run_until_parked();
    let (offset, _, _) = scroll(&mut cx);
    assert_eq!(offset, point(px(0.), px(0.)));
}

#[gpui::test]
fn a_conflicted_file_says_so_instead_of_no_changes(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::component::Root;
    use gpui_kit::{AppContext, VisualTestContext};
    use std::cell::RefCell;
    use std::rc::Rc;

    let Some(folder) = temp_repo("conflict") else {
        eprintln!("git not available, skipping");
        return;
    };
    let commit = |text: &str| {
        std::fs::write(folder.join("note.txt"), text).unwrap();
        run_git(&folder, &["add", "."]);
        run_git(&folder, &["commit", "-q", "-m", text]);
    };
    commit("base");
    run_git(&folder, &["switch", "-q", "-c", "theirs"]);
    commit("theirs");
    run_git(&folder, &["switch", "-q", "main"]);
    commit("ours");
    let merge = std::process::Command::new("git")
        .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
        .args(["merge", "-q", "theirs"])
        .current_dir(&folder)
        .output()
        .unwrap();
    assert!(!merge.status.success(), "a conflict");

    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::settings_file::init_in_memory(cx);
        init(cx);
    });
    let captured = Rc::new(RefCell::new(None));
    let capture = captured.clone();
    let window = cx.add_window(move |window, cx| {
        let page = cx.new(|cx| GitPage::new(window, cx));
        *capture.borrow_mut() = Some(page.clone());
        Root::new(page, window, cx)
    });
    let page = captured.borrow().clone().unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.update(|window, cx| {
        page.update(cx, |page, cx| {
            page.show(vec![folder.clone()], None, window, cx)
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        page.update(cx, |page, cx| {
            page.select((DiffSide::Unstaged, "note.txt".to_owned()), window, cx)
        })
    });
    cx.run_until_parked();
    let message = cx.update(|_, cx| page.read(cx).diff.as_ref().unwrap().message());
    assert!(
        message
            .as_ref()
            .is_some_and(|text| text.contains("conflict")),
        "{message:?}"
    );
    let _ = std::fs::remove_dir_all(&folder);
}
