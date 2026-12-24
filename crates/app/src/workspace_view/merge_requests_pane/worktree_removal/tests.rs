use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::TestAppContext;
use workspace_model::FeatureSwitch;
use workspace_model::gitlab::agent_prompt::AgentRun;
use workspace_model::gitlab::seen::{SeenFile, WorktreeRecord};

use super::super::tests::{
    URL, claude_at, clone_with_review_branch, git_in, last_launch, open, review_run, run_and_count,
    subscribe_with_folder, toasts,
};
use super::*;
use crate::settings_file;
use crate::workspace_view::tests::PanesHarness;

/// Merge request !7's worktree made by a run and recorded, its tab open; `None` without git.
struct Ended {
    h: PanesHarness,
    repo: PathBuf,
    file: PathBuf,
}

impl Ended {
    fn new(name: &str, cx: &mut TestAppContext) -> Option<Self> {
        let launchers = std::rc::Rc::from([claude_at("/opt/claude")]);
        let mut h = PanesHarness::with_launchers(name, launchers, cx);
        let repo = clone_with_review_branch(&h.folder)?;
        let head = ["update-ref", "refs/merge-requests/7/head", "fix-login"];
        assert!(git_in(&h.folder.join("origin"), &head));
        subscribe_with_folder(&mut h, &repo);
        let file = h.folder.join("merge_requests.json");
        let seen = SeenFile::new(file.clone());
        h.cx.update(|_, cx| {
            settings_file::update(cx, |settings| settings.gitlab_run_in_worktree = true);
            merge_request_poller::use_seen_file(seen, cx);
        });
        open(&mut h);
        assert_eq!(run_and_count(&mut h, &review_run()).0, 2);
        let mut ended = Self { h, repo, file };
        ended.settle();
        assert_eq!(ended.records().len(), 1);
        Some(ended)
    }

    /// [`Self::new`], the tab in the worktree closed.
    fn without_tab(name: &str, cx: &mut TestAppContext) -> Option<Self> {
        let mut ended = Self::new(name, cx)?;
        let workspace = ended.h.workspace.clone();
        ended.h.cx.update(|window, cx| {
            workspace.update(cx, |w, cx| w.close_tab(w.active, window, cx));
        });
        ended.settle();
        assert_eq!(workspace.read_with(&ended.h.cx, |w, _| w.tabs.len()), 1);
        Some(ended)
    }

    /// Let the toasts closed fade out.
    fn settle(&mut self) {
        self.h.cx.executor().advance_clock(Duration::from_secs(2));
        self.h.cx.run_until_parked();
    }

    fn worktree(&self) -> PathBuf {
        self.h.folder.join("repo-worktrees").join("mr-7")
    }

    fn records(&self) -> Vec<WorktreeRecord> {
        let state = SeenFile::new(self.file.clone()).load().unwrap();
        state.worktrees(URL).to_vec()
    }

    /// A check found that the merge request ended.
    fn check(&mut self) {
        let records = self.records();
        self.h.cx.update(|_, cx| {
            merge_request_poller::inject_closed_worktrees(URL, records, cx);
        });
        self.h.cx.run_until_parked();
    }
}

#[gpui::test]
fn an_ended_merge_requests_worktree_goes_without_a_word_once_its_tab_is_closed(
    cx: &mut TestAppContext,
) {
    let Some(mut ended) = Ended::new("mr-removal", cx) else {
        return;
    };
    ended.check();
    assert!(ended.worktree().join("fix.txt").is_file(), "a tab is in it");
    assert_eq!((ended.records().len(), toasts(&mut ended.h)), (1, 0));

    let workspace = ended.h.workspace.clone();
    ended.h.cx.update(|window, cx| {
        workspace.update(cx, |w, cx| w.close_tab(w.active, window, cx));
    });
    ended.settle();
    assert!(ended.worktree().is_dir(), "not before the next check");
    ended.check();
    assert!(!ended.h.folder.join("repo-worktrees").exists());
    assert!(ended.repo.join("a.txt").is_file());
    assert_eq!((ended.records().len(), toasts(&mut ended.h)), (0, 0));

    assert_eq!(
        run_and_count(&mut ended.h, &review_run()).0,
        2,
        "made again"
    );
    assert!(ended.worktree().join("fix.txt").is_file());
    assert_eq!(ended.records().len(), 1);
}

#[gpui::test]
fn work_in_it_keeps_it_and_is_told_once(cx: &mut TestAppContext) {
    let Some(mut ended) = Ended::without_tab("mr-removal-work", cx) else {
        return;
    };
    let work = ended.worktree().join("notes.txt");
    fs::write(&work, "mine").unwrap();
    ended.check();
    assert_eq!(toasts(&mut ended.h), 1);
    assert!(work.is_file() && ended.records()[0].told_kept);
    ended.h.cx.update(|window, cx| {
        use gpui_kit::component::WindowExt;
        window.clear_notifications(cx);
    });
    ended.settle();
    ended.check();
    assert_eq!(toasts(&mut ended.h), 0, "never repeated");
    assert!(work.is_file());

    fs::remove_file(&work).unwrap();
    ended.check();
    assert!(!ended.worktree().exists());
}

#[gpui::test]
fn nothing_is_said_with_notifications_off(cx: &mut TestAppContext) {
    let Some(mut ended) = Ended::without_tab("mr-removal-silent", cx) else {
        return;
    };
    ended.h.cx.update(|_, cx| {
        settings_file::update(cx, |settings| {
            settings.in_app_notifications = FeatureSwitch::new(false);
        });
    });
    fs::write(ended.worktree().join("notes.txt"), "mine").unwrap();
    ended.check();
    assert_eq!(toasts(&mut ended.h), 0);
    assert!(ended.worktree().is_dir());
}

#[gpui::test]
fn a_run_preparing_any_worktree_puts_the_removal_off(cx: &mut TestAppContext) {
    let Some(mut ended) = Ended::without_tab("mr-removal-run", cx) else {
        return;
    };
    let workspace = ended.h.workspace.clone();
    for path in [ended.worktree(), ended.worktree().with_file_name("mr-8")] {
        let claim = workspace.update(&mut ended.h.cx, |w, _| w.claim_working_tree(&path));
        assert!(claim.is_some());
        ended.check();
        assert!(ended.worktree().is_dir(), "{}", path.display());
        drop(claim);
    }
    // A run asked for while it is removed is refused.
    let path = ended.worktree();
    let hold = workspace.update(&mut ended.h.cx, |w, cx| w.hold_worktree(&path, cx));
    assert!(hold.is_some());
    assert_eq!(run_and_count(&mut ended.h, &review_run()), (1, 1));
    drop(hold);
    ended.check();
    assert!(!path.exists());
}

/// Merge request !8, the user's own on the branch that is in !7's worktree.
fn same_branch_run() -> AgentRun {
    AgentRun {
        iid: 8,
        mine: true,
        ..review_run()
    }
}

#[gpui::test]
fn a_run_that_would_open_in_the_worktree_being_removed_is_refused_and_others_go_on(
    cx: &mut TestAppContext,
) {
    let Some(mut ended) = Ended::without_tab("mr-removal-elsewhere", cx) else {
        return;
    };
    let path = ended.worktree();
    assert!(git_in(&path, &["switch", "-q", "fix-login"]));
    let head = ["update-ref", "refs/merge-requests/8/head", "fix-login"];
    assert!(git_in(&ended.h.folder.join("origin"), &head));
    let workspace = ended.h.workspace.clone();
    let hold = workspace.update(&mut ended.h.cx, |w, cx| w.hold_worktree(&path, cx));
    assert!(hold.is_some());
    assert_eq!(
        run_and_count(&mut ended.h, &same_branch_run()),
        (1, 1),
        "the refusal"
    );
    let reviewed = AgentRun {
        mine: false,
        ..same_branch_run()
    };
    assert_eq!(run_and_count(&mut ended.h, &reviewed).0, 2);
    let its_own = path.with_file_name("mr-8");
    assert_eq!(last_launch(&mut ended.h).cwd, Some(its_own));
    drop(hold);
    assert_eq!(run_and_count(&mut ended.h, &same_branch_run()).0, 3);
    assert_eq!(last_launch(&mut ended.h).cwd, Some(path));
}

#[cfg(windows)]
#[gpui::test]
fn a_worktree_only_partly_removed_is_told_once_and_forgotten(cx: &mut TestAppContext) {
    use std::os::windows::fs::OpenOptionsExt;

    /// Others may read it, not delete it.
    const FILE_SHARE_READ: u32 = 1;

    let Some(mut ended) = Ended::without_tab("mr-removal-partly", cx) else {
        return;
    };
    let fix = ended.worktree().join("fix.txt");
    let mut options = fs::OpenOptions::new();
    options.read(true).share_mode(FILE_SHARE_READ);
    let in_use = options.open(&fix).unwrap();
    // Told before of work that kept it: this is something else.
    let record = ended.records()[0].clone();
    SeenFile::new(ended.file.clone()).tell_kept(URL, &record);
    ended.check();
    assert!(fix.exists());
    assert_eq!((ended.records().len(), toasts(&mut ended.h)), (0, 1));
    drop(in_use);
    ended.check();
    assert_eq!(toasts(&mut ended.h), 1, "never repeated");
}

#[gpui::test]
fn a_tab_or_an_unsaved_file_opened_meanwhile_stops_the_removal(cx: &mut TestAppContext) {
    let Some(mut ended) = Ended::without_tab("mr-removal-late", cx) else {
        return;
    };
    let workspace = ended.h.workspace.clone();
    let path = ended.worktree();
    let hold = workspace
        .update(&mut ended.h.cx, |w, cx| w.hold_worktree(&path, cx))
        .unwrap();
    let still =
        |ended: &mut Ended| workspace.update(&mut ended.h.cx, |w, cx| w.still_holds(&hold, cx));
    assert!(still(&mut ended));
    let run = workspace.update(&mut ended.h.cx, |w, _| {
        w.claim_working_tree(&path.with_file_name("mr-8"))
    });
    assert!(!still(&mut ended), "a run started");
    drop(run);
    assert!(still(&mut ended));

    let file = ended.h.open_dirty_viewer();
    assert!(!still(&mut ended), "a file opened");
    let folder = file.upgrade().unwrap().read_with(&ended.h.cx, |file, _| {
        file.path().unwrap().parent().unwrap().to_path_buf()
    });
    let folders = workspace.update(&mut ended.h.cx, |w, cx| w.folders_in_use(cx));
    assert!(folders.contains(&folder));
}
