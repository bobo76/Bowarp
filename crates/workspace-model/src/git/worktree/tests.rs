use std::fs;

use super::*;
use crate::git::checkout::tests::{advance_origin_feature, commit, head_of, origin_and_clone};
use crate::git::read_branches;
use crate::git::tests::{TempDir, git};

pub(in crate::git::worktree) const IID: u64 = 112;

/// A bare "origin" with `main`, `feature` and merge request !112's head (at `feature`), and its
/// clone at `folder/app`, on `main`.
pub(in crate::git::worktree) struct Project {
    origin: TempDir,
    pub(in crate::git::worktree) folder: TempDir,
}

impl Project {
    /// `None` without git.
    pub(in crate::git::worktree) fn new() -> Option<Self> {
        let (origin, _) = origin_and_clone()?;
        let folder = TempDir::new();
        let args = ["clone", "-q", "-b", "main", origin.0.to_str()?, "app"];
        assert!(git(&folder.0, &args));
        let project = Self { origin, folder };
        assert!(git(
            &project.app(),
            &["config", "core.hooksPath", ".no-hooks"]
        ));
        project.move_head("feature");
        Some(project)
    }

    pub(in crate::git::worktree) fn app(&self) -> PathBuf {
        self.folder.0.join("app")
    }

    pub(in crate::git::worktree) fn worktree_path(&self) -> PathBuf {
        self.folder.0.join("app-worktrees").join("mr-112")
    }

    /// Point the merge request's head at origin's `branch`.
    fn move_head(&self, branch: &str) {
        let commit = head_of(&self.origin.0, branch);
        let args = ["update-ref", "refs/merge-requests/112/head", &commit];
        assert!(git(&self.origin.0, &args));
    }

    /// The author pushed file `name`.
    fn advance(&self, name: &str) {
        advance_origin_feature(&self.origin, name);
        self.move_head("feature");
    }

    /// The author rebased: the head and `feature` are now a commit that doesn't hold the old one.
    pub(in crate::git::worktree) fn rebase(&self) {
        let other = TempDir::new();
        let origin = self.origin.0.to_str().unwrap();
        assert!(git(
            &other.0,
            &["clone", "-q", "-b", "main", origin, "author"]
        ));
        let author = other.0.join("author");
        commit(&author, "rebased.txt");
        assert!(git(
            &author,
            &["push", "-q", "origin", "HEAD:refs/heads/rebased"]
        ));
        let rebased = head_of(&self.origin.0, "rebased");
        assert!(git(
            &self.origin.0,
            &["update-ref", "refs/heads/feature", &rebased]
        ));
        assert!(git(
            &self.origin.0,
            &["update-ref", "-d", "refs/heads/rebased"]
        ));
        self.move_head("feature");
    }

    pub(in crate::git::worktree) fn head(&self) -> MergeRequestWorktree {
        MergeRequestWorktree::locate(&self.app(), IID, WorktreeSource::Head).unwrap()
    }

    pub(in crate::git::worktree) fn feature(&self) -> MergeRequestWorktree {
        let source = WorktreeSource::Branch("feature".to_string());
        MergeRequestWorktree::locate(&self.app(), IID, source).unwrap()
    }

    /// The worktree with the merge request's head, made.
    pub(in crate::git::worktree) fn with_head_worktree() -> Option<Self> {
        let project = Self::new()?;
        assert_eq!(project.head().prepare(), made(&project.worktree_path()));
        Some(project)
    }
}

pub(in crate::git::worktree) fn made(folder: &Path) -> Preparation {
    Preparation {
        made: true,
        ended: Ok(Readiness::Open(folder.to_path_buf())),
    }
}

fn reused(folder: &Path) -> Preparation {
    Preparation::unmade(Ok(Readiness::Open(folder.to_path_buf())))
}

fn behind() -> Preparation {
    Preparation::unmade(Ok(Readiness::Behind))
}

#[test]
fn a_reviewed_merge_requests_head_is_put_in_a_worktree_beside_the_folder_without_a_branch() {
    let Some(project) = Project::new() else {
        return;
    };
    fs::write(project.app().join("a.txt"), "my work").unwrap();
    assert_eq!(project.head().prepare(), made(&project.worktree_path()));
    let path = project.worktree_path();
    assert!(path.join("b.txt").is_file());
    assert_eq!(
        head_of(&path, "HEAD"),
        head_of(&project.origin.0, "feature")
    );
    assert_eq!(checked_out_branch(&path), None, "detached");
    let branches = read_branches(&project.app()).unwrap();
    let locals: Vec<_> = branches.local.iter().map(|branch| &branch.name).collect();
    assert_eq!(locals, ["main"], "no local branch");
    let remotes: Vec<_> = branches.remote.iter().map(|branch| &branch.name).collect();
    assert_eq!(
        remotes,
        ["origin/feature"],
        "the app's references aren't listed"
    );
    let work = fs::read_to_string(project.app().join("a.txt")).unwrap();
    assert_eq!(work, "my work", "the project's folder isn't touched");
    assert_eq!(project.head().prepare(), reused(&path), "a second run");
}

#[test]
fn a_second_run_follows_the_authors_pushes_and_rebases() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    let path = project.worktree_path();
    project.advance("c.txt");
    assert_eq!(project.head().prepare(), behind());
    assert!(!path.join("c.txt").exists(), "not before the user agreed");
    assert_eq!(project.head().update(), Ok(path.clone()));
    assert!(path.join("c.txt").is_file());

    project.rebase();
    let fetch = [
        "fetch",
        "-q",
        "origin",
        "+feature:refs/remotes/origin/feature",
    ];
    assert!(git(&project.app(), &fetch), "the old head is on no remote");
    assert_eq!(project.head().prepare(), behind());
    assert_eq!(
        project.head().update(),
        Ok(path.clone()),
        "no local commits"
    );
    assert!(path.join("rebased.txt").is_file() && !path.join("c.txt").exists());
}

#[test]
fn a_worktree_with_uncommitted_changes_isnt_updated() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    let path = project.worktree_path();
    fs::write(path.join("notes.txt"), "mine").unwrap();
    assert_eq!(
        project.head().prepare(),
        reused(&path),
        "at the head: it opens"
    );
    project.advance("c.txt");
    assert_eq!(project.head().prepare(), behind());
    let refusal = project.head().update().unwrap_err();
    let start = "The worktree of !112 has uncommitted changes: commit or discard them in ";
    assert!(refusal.starts_with(start), "{refusal}");
    assert!(refusal.contains(&path.display().to_string()), "{refusal}");
    assert!(path.join("notes.txt").is_file() && !path.join("c.txt").exists());
}

#[test]
fn a_detached_worktree_with_commits_of_its_own_isnt_updated_until_they_are_safe() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    let path = project.worktree_path();
    commit(&path, "own.txt");
    let own = head_of(&path, "HEAD");
    project.advance("c.txt");
    assert_eq!(project.head().prepare(), behind());
    let refusal = project.head().update().unwrap_err();
    assert!(
        refusal.contains("has commits that aren't pushed"),
        "{refusal}"
    );
    assert_eq!(head_of(&path, "HEAD"), own);

    assert!(git(&path, &["push", "-q", "origin", "HEAD:refs/heads/own"]));
    assert_eq!(project.head().update(), Ok(path.clone()));
    assert!(path.join("c.txt").is_file());

    // On a local branch, still detached.
    commit(&path, "more.txt");
    assert!(git(&path, &["branch", "kept"]));
    project.advance("d.txt");
    assert_eq!(project.head().prepare(), behind());
    assert_eq!(project.head().update(), Ok(path));
}

#[test]
fn something_else_where_the_worktree_goes_is_refused_and_left_alone() {
    let Some(project) = Project::new() else {
        return;
    };
    let path = project.worktree_path();
    fs::create_dir_all(&path).unwrap();
    let refused = |project: &Project| {
        let preparation = project.head().prepare();
        assert!(!preparation.made);
        let reason = preparation.ended.unwrap_err();
        let expected = "exists and isn't a worktree of this repository: move it away.";
        assert!(reason.ends_with(expected), "{reason}");
    };
    refused(&project);
    // Another repository there.
    assert!(git(&path, &["init", "-q", "-b", "main"]));
    commit(&path, "theirs.txt");
    refused(&project);
    assert!(path.join("theirs.txt").is_file());
}

#[test]
fn a_worktree_whose_folder_was_deleted_is_made_again() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    let path = project.worktree_path();
    fs::remove_dir_all(&path).unwrap();
    project.advance("c.txt");
    assert_eq!(project.head().prepare(), made(&path));
    assert!(path.join("c.txt").is_file());
}

#[test]
fn a_gone_folder_whose_worktree_held_unpushed_commits_is_refused_until_a_branch_keeps_them() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    let path = project.worktree_path();
    commit(&path, "own.txt");
    let own = head_of(&path, "HEAD");
    fs::remove_dir_all(&path).unwrap();
    let refused = project.head().prepare();
    assert!(!refused.made && !path.exists());
    let reason = refused.ended.unwrap_err();
    let start = format!(
        "Couldn't make the worktree of !112: its folder {} is gone",
        path.display()
    );
    assert!(reason.starts_with(&start), "{reason}");
    assert!(
        reason.contains(&format!("\"git branch <name> {own}\"")),
        "{reason}"
    );

    assert!(git(&project.app(), &["branch", "kept", &own]));
    assert_eq!(project.head().prepare(), made(&path));
    assert_eq!(head_of(&project.app(), "kept"), own);
}

#[test]
fn a_renamed_folder_whose_worktree_held_unpushed_commits_can_be_put_back() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    let path = project.worktree_path();
    commit(&path, "own.txt");
    let own = head_of(&path, "HEAD");
    let renamed = path.with_file_name("renamed");
    fs::rename(&path, &renamed).unwrap();
    assert!(project.head().prepare().ended.is_err());
    assert!(!path.exists(), "no second worktree sharing its git folder");
    fs::rename(&renamed, &path).unwrap();
    assert_eq!(project.head().prepare(), behind());
    assert_eq!(head_of(&path, "HEAD"), own);
}

#[test]
fn a_gone_folder_whose_worktree_was_on_a_branch_is_made_again() {
    let Some(project) = Project::new() else {
        return;
    };
    let path = project.worktree_path();
    assert_eq!(project.feature().prepare(), made(&path));
    commit(&path, "own.txt");
    fs::remove_dir_all(&path).unwrap();
    assert_eq!(project.feature().prepare(), made(&path));
    assert!(path.join("own.txt").is_file(), "the branch kept it");

    // On a branch without a commit yet: git lists it with a commit of zeros.
    assert!(git(&path, &["switch", "-q", "--orphan", "empty"]));
    fs::remove_dir_all(&path).unwrap();
    assert_eq!(project.head().prepare(), made(&path));
}

#[test]
fn a_locked_worktree_whose_folder_is_gone_stays_registered() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    let path = project.worktree_path();
    let lock = ["worktree", "lock", path.to_str().unwrap()];
    assert!(git(&project.app(), &lock));
    fs::remove_dir_all(&path).unwrap();
    assert!(project.head().prepare().ended.is_err() && !path.exists());
    let listed = list_worktrees(&project.app()).unwrap();
    assert!(listed.iter().any(|entry| same_folder(&entry.path, &path)));
}

#[test]
fn a_worktree_that_came_back_since_it_was_listed_isnt_removed() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    let path = project.worktree_path();
    fs::remove_dir_all(&path).unwrap();
    let listed_while_gone = project.head();
    assert_eq!(project.head().prepare(), made(&path), "another instance's");
    let removed = listed_while_gone.forget_gone();
    assert!(path.join("b.txt").is_file(), "deleted: {removed:?}");
    assert!(removed.is_err());
}

#[test]
fn a_worktree_git_made_before_a_hook_failed_counts_as_made() {
    let Some(project) = Project::new() else {
        return;
    };
    let hooks = project.folder.0.join("hooks");
    fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join("post-checkout");
    fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let hooks_path = ["config", "core.hooksPath", hooks.to_str().unwrap()];
    assert!(git(&project.app(), &hooks_path));
    let preparation = project.head().prepare();
    assert!(preparation.ended.is_err(), "the hook's failure is told");
    assert!(project.worktree_path().join("b.txt").is_file());
    assert!(preparation.made, "so it is recorded");
    let (main, path) = (project.app(), project.worktree_path());
    assert_eq!(remove_worktree(&main, &path, IID), Ok(Removed::Whole));
}

/// The user's file `name` in `project`'s worktree, where every such name is ignored.
fn ignored_file(project: &Project, name: &str) -> PathBuf {
    let exclude = project.app().join(".git").join("info").join("exclude");
    fs::write(exclude, "secret.env\nb.txt\n").unwrap();
    let file = project.worktree_path().join(name);
    fs::write(&file, "mine").unwrap();
    file
}

/// `worktree`'s update is refused, naming ignored file `name` and the folder, and keeps it.
fn assert_ignored_file_kept(project: &Project, worktree: &MergeRequestWorktree, name: &str) {
    assert_eq!(worktree.prepare(), behind());
    let updated = worktree.update();
    let file = project.worktree_path().join(name);
    assert_eq!(fs::read_to_string(file).unwrap(), "mine", "{updated:?}");
    let refusal = updated.unwrap_err();
    let start = format!(
        "Couldn't update the worktree of !112 in {}: ",
        project.worktree_path().display()
    );
    assert!(
        refusal.starts_with(&start) && refusal.contains(name),
        "{refusal}"
    );
}

#[test]
fn an_ignored_file_the_new_head_tracks_isnt_overwritten() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    let file = ignored_file(&project, "secret.env");
    project.advance("secret.env");
    assert_ignored_file_kept(&project, &project.head(), "secret.env");
    fs::remove_file(file).unwrap();
    assert_eq!(project.head().update(), Ok(project.worktree_path()));
}

#[test]
fn an_ignored_file_the_users_branch_tracks_isnt_overwritten_by_a_fast_forward_or_a_switch() {
    let Some(project) = Project::new() else {
        return;
    };
    let path = project.worktree_path();
    assert_eq!(project.feature().prepare(), made(&path));
    ignored_file(&project, "secret.env");
    project.advance("secret.env");
    assert_ignored_file_kept(&project, &project.feature(), "secret.env");

    assert!(git(&path, &["switch", "-q", "-c", "side", "origin/main"]));
    ignored_file(&project, "b.txt");
    assert_ignored_file_kept(&project, &project.feature(), "b.txt");
    assert_eq!(
        checked_out_branch(&path).as_deref(),
        Some("refs/heads/side")
    );
}

#[test]
fn the_users_own_merge_request_gets_its_branch_fast_forwarded_by_a_second_run() {
    let Some(project) = Project::new() else {
        return;
    };
    let path = project.worktree_path();
    assert_eq!(project.feature().prepare(), made(&path));
    assert_eq!(
        checked_out_branch(&path).as_deref(),
        Some("refs/heads/feature")
    );
    let upstream = head_of(&path, "feature@{upstream}");
    assert_eq!(upstream, head_of(&project.app(), "origin/feature"));

    commit(&path, "own.txt");
    assert_eq!(
        project.feature().prepare(),
        reused(&path),
        "ahead of origin"
    );
    assert!(git(&path, &["push", "-q", "origin", "feature"]));
    project.advance("c.txt");
    assert_eq!(project.feature().prepare(), behind());
    assert_eq!(project.feature().update(), Ok(path.clone()));
    assert!(path.join("c.txt").is_file() && path.join("own.txt").is_file());

    // Diverged: refused as the checkout does, nothing lost.
    commit(&path, "more.txt");
    project.rebase();
    assert_eq!(project.feature().prepare(), behind());
    let refusal = project.feature().update().unwrap_err();
    assert!(
        refusal.contains("has diverged from origin/feature"),
        "{refusal}"
    );
    assert!(path.join("more.txt").is_file());
}

#[test]
fn an_existing_local_branch_is_used_and_one_tracking_something_else_refused() {
    let Some(project) = Project::new() else {
        return;
    };
    let app = project.app();
    assert!(git(
        &app,
        &["branch", "-q", "--no-track", "feature", "main"]
    ));
    let refused = project.feature().prepare();
    assert!(!refused.made && !project.worktree_path().exists());
    let reason = refused.ended.unwrap_err();
    assert!(reason.contains("doesn't track origin/feature"), "{reason}");

    assert!(git(
        &app,
        &[
            "branch",
            "-q",
            "--set-upstream-to=origin/feature",
            "feature"
        ]
    ));
    project.advance("c.txt");
    let path = project.worktree_path();
    assert_eq!(project.feature().prepare(), made(&path));
    assert!(path.join("c.txt").is_file(), "fast-forwarded");
}

#[test]
fn a_branch_checked_out_elsewhere_opens_there_without_a_fetch() {
    let Some(project) = Project::new() else {
        return;
    };
    let app = project.app();
    assert!(git(&app, &["switch", "-q", "feature"]));
    fs::write(app.join("a.txt"), "my work").unwrap();
    let before = head_of(&app, "origin/feature");
    project.advance("c.txt");
    assert_eq!(project.feature().prepare(), reused(&native(&app)));
    assert_eq!(head_of(&app, "origin/feature"), before, "no fetch");
    assert!(!project.worktree_path().exists());

    // In a linked worktree of the user's.
    assert!(git(&app, &["commit", "-q", "-a", "-m", "work"]));
    assert!(git(&app, &["switch", "-q", "main"]));
    assert!(git(&app, &["worktree", "add", "-q", "../mine", "feature"]));
    let mine = project.folder.0.join("mine");
    assert_eq!(project.feature().prepare(), reused(&mine));
}

#[test]
fn a_linked_worktree_as_the_projects_folder_doesnt_nest_and_a_subfolder_is_kept() {
    let Some(project) = Project::new() else {
        return;
    };
    let app = project.app();
    assert!(git(
        &app,
        &["worktree", "add", "-q", "--detach", "../linked", "main"]
    ));
    let linked = project.folder.0.join("linked");
    fs::create_dir_all(linked.join("docs")).unwrap();
    let locate = |folder: &Path| MergeRequestWorktree::locate(folder, IID, WorktreeSource::Head);
    let from_linked = locate(&linked.join("docs")).unwrap();
    assert_eq!(from_linked.path(), project.worktree_path());
    assert_eq!(from_linked.main(), app);
    assert_eq!(main_working_tree(&linked), app);
    let path = project.worktree_path();
    assert_eq!(
        from_linked.prepare(),
        made(&path),
        "no such subfolder there"
    );
    fs::create_dir_all(path.join("docs")).unwrap();
    assert_eq!(from_linked.prepare(), reused(&path.join("docs")));
}

#[test]
fn a_failed_fetch_or_a_folder_outside_git_makes_nothing() {
    let Some(project) = Project::new() else {
        return;
    };
    let gone = ["update-ref", "-d", "refs/merge-requests/112/head"];
    assert!(git(&project.origin.0, &gone));
    let preparation = project.head().prepare();
    assert!(!preparation.made && !project.worktree_path().exists());
    let reason = preparation.ended.unwrap_err();
    assert!(
        reason.starts_with("Couldn't fetch !112 from origin: "),
        "{reason}"
    );
    let outside = &project.folder.0;
    if locate(outside).is_none() {
        let reason = MergeRequestWorktree::locate(outside, IID, WorktreeSource::Head);
        assert!(reason.unwrap_err().contains("is not in a git repository"));
    }
}

#[test]
fn listed_working_trees_give_their_branch_and_the_worktrees_go_beside_the_main_one() {
    let output = "worktree C:/dev/app\nHEAD 1f\nbranch refs/heads/main\n\n\
                  worktree C:/dev/app 2\nHEAD 2f\ndetached\nlocked branch x\n\n";
    let entry = |path: &str, head: &str, branch: Option<&str>| ListedWorktree {
        locked: branch.is_none(),
        path: path.into(),
        head: head.to_string(),
        branch: branch.map(str::to_string),
    };
    let expected = [
        entry("C:/dev/app", "1f", Some("refs/heads/main")),
        entry("C:/dev/app 2", "2f", None),
    ];
    assert_eq!(parse_worktrees(output), expected);
    let beside = worktrees_folder(Path::new("/dev/app"));
    assert_eq!(beside.as_deref(), Some(Path::new("/dev/app-worktrees")));
    assert_eq!(worktrees_folder(Path::new("/")), None);
}
