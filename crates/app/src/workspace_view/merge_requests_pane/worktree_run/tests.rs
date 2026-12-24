use std::fs;
use std::path::Path;
use std::time::Duration;

use gpui_kit::TestAppContext;
use term_core::SessionEvent;
use workspace_model::gitlab::seen::SeenFile;

use super::super::tests::{
    URL, claude_at, clone_with_review_branch, current_branch, git_in, last_launch, open,
    review_run, run_and_count, set_checkout, subscribe_with_folder, toasts,
};
use super::*;
use crate::workspace_view::tests::PanesHarness;

/// "Run in a separate worktree" on, project 1's folder a clone on `main`, its merge request !7's
/// head at origin's `fix-login`; `None` without git.
fn harness(name: &str, cx: &mut TestAppContext) -> Option<(PanesHarness, PathBuf)> {
    let launchers = std::rc::Rc::from([claude_at("/opt/claude")]);
    let mut h = PanesHarness::with_launchers(name, launchers, cx);
    let repo = clone_with_review_branch(&h.folder)?;
    move_head(&h, "fix-login");
    subscribe_with_folder(&mut h, &repo);
    h.cx.update(|_, cx| {
        settings_file::update(cx, |settings| settings.gitlab_run_in_worktree = true);
    });
    open(&mut h);
    Some((h, repo))
}

/// Point merge request !7's head at origin's `branch`.
fn move_head(h: &PanesHarness, branch: &str) {
    let args = ["update-ref", "refs/merge-requests/7/head", branch];
    assert!(git_in(&h.folder.join("origin"), &args));
}

/// Let the toasts closed fade out.
fn settle(h: &mut PanesHarness) {
    h.cx.executor().advance_clock(Duration::from_secs(2));
    h.cx.run_until_parked();
}

fn worktree_of(h: &PanesHarness) -> PathBuf {
    h.folder.join("repo-worktrees").join("mr-7")
}

fn tab_count(h: &PanesHarness) -> usize {
    h.workspace
        .read_with(&h.cx, |workspace, _| workspace.tabs.len())
}

#[gpui::test]
fn the_tab_opens_in_the_merge_requests_worktree_and_the_folder_is_left_alone(
    cx: &mut TestAppContext,
) {
    let Some((mut h, repo)) = harness("mr-worktree", cx) else {
        return;
    };
    let file = h.folder.join("merge_requests.json");
    let seen = SeenFile::new(file.clone());
    h.cx.update(|_, cx| merge_request_poller::use_seen_file(seen, cx));
    // The worktree wins over the checkout, whose clean-tree refusal doesn't apply.
    set_checkout(&mut h, true);
    fs::write(repo.join("a.txt"), "my work").unwrap();

    assert_eq!(run_and_count(&mut h, &review_run()).0, 2);
    settle(&mut h);
    assert_eq!(
        toasts(&mut h),
        0,
        "the \"Preparing\" toast closed, no error"
    );
    let worktree = worktree_of(&h);
    assert_eq!(last_launch(&mut h).cwd, Some(worktree.clone()));
    assert!(worktree.join("fix.txt").is_file());
    assert_eq!(current_branch(&repo).as_deref(), Some("main"));
    assert_eq!(fs::read_to_string(repo.join("a.txt")).unwrap(), "my work");
    let recorded = SeenFile::new(file).load().unwrap();
    let [record] = recorded.worktrees(URL) else {
        panic!("{recorded:?}");
    };
    assert_eq!((record.project_id, record.iid), (1, 7));
    assert_eq!((&record.main, &record.path), (&repo, &worktree));
}

#[gpui::test]
fn its_tabs_stay_with_the_projects_tabs(cx: &mut TestAppContext) {
    let Some((mut h, repo)) = harness("mr-worktree-place", cx) else {
        return;
    };
    let shell = |folder: &Path| {
        let kind = term_core::SessionKind::Shell;
        let program = Some("/bin/sh".into());
        term_core::LaunchSpec::new(kind, program, Vec::new(), Some(folder.to_path_buf()))
    };
    let outside = h.folder.join("elsewhere");
    fs::create_dir_all(&outside).unwrap();
    let workspace = h.workspace.clone();
    // Tabs: the harness's, the project's, one elsewhere (selected).
    let (project, elsewhere) = h.cx.update(|window, cx| {
        workspace.update(cx, |w, cx| {
            w.open_tab_or_notify(shell(&repo), window, cx);
            let project = w.active_tab().unwrap().id;
            w.open_tab_or_notify(shell(&outside), window, cx);
            (project, w.active_tab().unwrap().id)
        })
    });
    let order = |h: &mut PanesHarness| {
        h.cx.update(|_, cx| {
            let w = workspace.read(cx);
            (w.layout.tabs(), w.active_tab().unwrap().id)
        })
    };
    run_and_count(&mut h, &review_run());
    let (tabs, first_run) = order(&mut h);
    assert_eq!(tabs[1..], [project, first_run, elsewhere]);

    // From elsewhere again: after the tab in the worktree, which counts as the project's.
    h.cx.update(|window, cx| {
        workspace.update(cx, |w, cx| {
            let index = w.tab_index(elsewhere).unwrap();
            w.activate(index, window, cx);
        })
    });
    run_and_count(&mut h, &review_run());
    let (tabs, second_run) = order(&mut h);
    assert_eq!(tabs[1..], [project, first_run, second_run, elsewhere]);
}

#[gpui::test]
fn a_busy_tab_in_the_worktree_is_asked_about_before_it_moves(cx: &mut TestAppContext) {
    let Some((mut h, _)) = harness("mr-worktree-busy", cx) else {
        return;
    };
    assert_eq!(run_and_count(&mut h, &review_run()).0, 2);
    let workspace = h.workspace.clone();
    h.cx.update(|_, cx| {
        let view = workspace.read(cx).active_tab().unwrap().view.clone();
        view.update(cx, |view, cx| {
            view.revive_for_test();
            view.dispatch_test_event(SessionEvent::CommandStarted(Some("sleep 9".into())), cx);
        });
        let busy = workspace.read(cx).in_use(cx).len();
        assert_eq!(busy, 1);
    });
    // At the merge request's head: nothing changes, nothing is asked.
    assert_eq!(run_and_count(&mut h, &review_run()).0, 3);

    move_head(&h, "main");
    let asked = |h: &mut PanesHarness| h.cx.update(|window, cx| window.has_active_dialog(cx));
    assert_eq!(run_and_count(&mut h, &review_run()).0, 3, "not yet");
    assert!(asked(&mut h));
    let fix = worktree_of(&h).join("fix.txt");
    assert!(fix.is_file(), "nothing moved");
    settle(&mut h);
    let while_asking = run_and_count(&mut h, &review_run());
    assert_eq!(while_asking, (3, 1), "refused while the question waits");

    h.cx.simulate_keystrokes("enter");
    h.cx.run_until_parked();
    settle(&mut h);
    assert!(!asked(&mut h));
    assert_eq!(tab_count(&h), 4);
    assert!(!fix.exists(), "at the new head");
}

#[gpui::test]
fn a_run_while_another_has_the_worktree_is_refused(cx: &mut TestAppContext) {
    let Some((mut h, _)) = harness("mr-worktree-twice", cx) else {
        return;
    };
    let (workspace, worktree) = (h.workspace.clone(), worktree_of(&h));
    let claim = workspace.update(&mut h.cx, |w, _| w.claim_working_tree(&worktree));
    assert!(claim.is_some());
    assert_eq!(run_and_count(&mut h, &review_run()), (1, 1), "the refusal");
    assert!(!worktree.exists());
    drop(claim);
    assert_eq!(run_and_count(&mut h, &review_run()).0, 2);
}

/// `folder` by its short name (`LONGFO~1`), or as it is where the drive makes none.
#[cfg(windows)]
fn short_name(folder: &Path) -> PathBuf {
    let short = format!("for %I in (\"{}\") do @echo %~sI", folder.display());
    let mut cmd = std::process::Command::new("cmd");
    // Raw: `cmd` doesn't read the quotes as other programs do.
    std::os::windows::process::CommandExt::raw_arg(&mut cmd, format!("/c {short}"));
    let printed = cmd.output().unwrap().stdout;
    PathBuf::from(String::from_utf8(printed).unwrap().trim())
}

#[cfg(windows)]
#[gpui::test]
fn a_project_folder_typed_by_its_short_name_names_the_same_worktree(cx: &mut TestAppContext) {
    let Some((mut h, repo)) = harness("mr-worktree-short-name", cx) else {
        return;
    };
    let file = h.folder.join("merge_requests.json");
    let seen = SeenFile::new(file.clone());
    h.cx.update(|_, cx| merge_request_poller::use_seen_file(seen, cx));
    let short = short_name(&repo);
    assert!(short.is_dir(), "{}", short.display());
    subscribe_with_folder(&mut h, &short);
    let (workspace, worktree) = (h.workspace.clone(), worktree_of(&h));
    let claim = workspace.update(&mut h.cx, |w, _| w.claim_working_tree(&worktree));
    assert_eq!(run_and_count(&mut h, &review_run()), (1, 1), "the refusal");
    drop(claim);
    assert_eq!(run_and_count(&mut h, &review_run()).0, 2);
    assert_eq!(last_launch(&mut h).cwd, Some(worktree.clone()));
    let recorded = SeenFile::new(file).load().unwrap();
    let record = &recorded.worktrees(URL)[0];
    assert_eq!((&record.main, &record.path), (&repo, &worktree));
}

#[gpui::test]
fn a_failure_opens_nothing_and_leaves_only_the_error(cx: &mut TestAppContext) {
    let Some((mut h, _)) = harness("mr-worktree-fails", cx) else {
        return;
    };
    let gone = ["update-ref", "-d", "refs/merge-requests/7/head"];
    assert!(git_in(&h.folder.join("origin"), &gone));
    run_and_count(&mut h, &review_run());
    settle(&mut h);
    assert_eq!((tab_count(&h), toasts(&mut h)), (1, 1));
    assert!(!worktree_of(&h).exists());

    // The user's own, with a branch git would read as an option: refused before any git.
    let option = AgentRun {
        mine: true,
        branch: "-f".to_owned(),
        ..review_run()
    };
    assert_eq!(run_and_count(&mut h, &option), (1, 2));
}

#[gpui::test]
fn the_users_own_branch_opens_where_it_is_checked_out(cx: &mut TestAppContext) {
    let Some((mut h, repo)) = harness("mr-worktree-own", cx) else {
        return;
    };
    let own = AgentRun {
        mine: true,
        ..review_run()
    };
    assert!(git_in(&repo, &["switch", "-q", "fix-login"]));
    assert_eq!(run_and_count(&mut h, &own).0, 2);
    assert_eq!(last_launch(&mut h).cwd, Some(repo.clone()));
    assert!(!worktree_of(&h).exists());

    assert!(git_in(&repo, &["switch", "-q", "main"]));
    assert_eq!(run_and_count(&mut h, &own).0, 3);
    let worktree = worktree_of(&h);
    assert_eq!(last_launch(&mut h).cwd, Some(worktree.clone()));
    assert_eq!(current_branch(&worktree).as_deref(), Some("fix-login"));
}
