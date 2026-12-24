use std::path::PathBuf;

use super::super::tests::{IID, Project, made};
use super::*;
use crate::git::checkout::tests::{commit, head_of};
use crate::git::tests::git;

fn main_of(project: &Project) -> PathBuf {
    project.head().main().to_path_buf()
}

fn check(project: &Project) -> Result<(), Kept> {
    check_removable(&main_of(project), &project.worktree_path(), IID)
}

fn remove(project: &Project) -> Result<Removed, Kept> {
    remove_worktree(&main_of(project), &project.worktree_path(), IID)
}

/// Have git ignore `names`, one per line, in `project`.
fn ignore(project: &Project, names: &str) {
    fs::write(project.app().join(".git/info/exclude"), names).unwrap();
}

/// A link to a folder as programs make them: a junction on Windows, where a symbolic link needs a
/// right. Taken out at the end of the test, so cleaning up can't go through it: declare it after
/// the `Project`.
struct FolderLink(PathBuf);

impl FolderLink {
    /// `target` needn't be there.
    fn new(link: PathBuf, target: &Path) -> Self {
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, &link).unwrap();
        #[cfg(windows)]
        {
            let (from, to) = (link.to_str().unwrap(), target.to_str().unwrap());
            let mklink = ["/c", "mklink", "/j", from, to];
            let made = std::process::Command::new("cmd").args(mklink).output();
            assert!(made.unwrap().status.success());
        }
        Self(link)
    }

    fn is_there(&self) -> bool {
        fs::symlink_metadata(&self.0).is_ok_and(|found| found.file_type().is_symlink())
    }
}

impl Drop for FolderLink {
    fn drop(&mut self) {
        if self.is_there() {
            #[cfg(unix)]
            let _ = fs::remove_file(&self.0);
            #[cfg(windows)]
            let _ = fs::remove_dir(&self.0);
        }
    }
}

fn app_references(project: &Project) -> Vec<String> {
    let args = [
        "for-each-ref",
        "--format=%(refname)",
        "refs/agent-workspace",
    ];
    let printed = read(&project.app(), &args).unwrap();
    printed.lines().map(str::to_string).collect()
}

/// The check and the removal both keep it for `work`, and nothing changed.
#[track_caller]
fn assert_kept_for(project: &Project, work: UnsavedWork) {
    assert_eq!(check(project), Err(Kept::Work(work)));
    assert_eq!(remove(project), Err(Kept::Work(work)));
    assert_all_there(project);
}

#[track_caller]
fn assert_kept_unsure(project: &Project) {
    let removed = remove(project);
    assert!(matches!(removed, Err(Kept::Unsure(_))), "{removed:?}");
    assert_all_there(project);
}

#[track_caller]
fn assert_all_there(project: &Project) {
    assert!(project.worktree_path().join("a.txt").is_file());
    assert_eq!(list_worktrees(&project.app()).unwrap().len(), 2);
    assert!(!app_references(project).is_empty());
}

#[test]
fn a_clean_worktree_goes_with_its_ignored_files_references_and_empty_folder() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    let path = project.worktree_path();
    fs::write(project.app().join(".git/info/exclude"), "target\n").unwrap();
    fs::create_dir(path.join("target")).unwrap();
    fs::write(path.join("target/out"), "built").unwrap();
    assert_eq!(check(&project), Ok(()));
    assert!(
        path.join("target/out").is_file(),
        "the check changes nothing"
    );

    assert_eq!(remove(&project), Ok(Removed::Whole));
    assert!(!path.parent().unwrap().exists());
    assert_eq!(app_references(&project), [""; 0]);
    assert_eq!(list_worktrees(&project.app()).unwrap().len(), 1);
    assert!(project.app().join("a.txt").is_file());
    assert_eq!(
        remove(&project),
        Ok(Removed::Whole),
        "nothing left to remove"
    );
}

#[test]
fn the_folder_of_worktrees_stays_while_something_else_is_in_it() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    let other = project.worktree_path().with_file_name("notes.txt");
    fs::write(&other, "mine").unwrap();
    assert_eq!(remove(&project), Ok(Removed::Whole));
    assert!(!project.worktree_path().exists() && other.is_file());
}

#[test]
fn uncommitted_and_untracked_files_keep_it() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    let path = project.worktree_path();
    // Not listed by a plain `git status` then.
    let hide = ["config", "status.showUntrackedFiles", "no"];
    assert!(git(&project.app(), &hide));
    fs::write(path.join("new.txt"), "mine").unwrap();
    assert_kept_for(&project, UnsavedWork::Uncommitted);
    fs::remove_file(path.join("new.txt")).unwrap();
    fs::write(path.join("b.txt"), "changed").unwrap();
    assert_kept_for(&project, UnsavedWork::Uncommitted);
    assert!(git(&path, &["add", "."]));
    assert_kept_for(&project, UnsavedWork::Uncommitted);
}

#[test]
fn a_detached_heads_own_commits_keep_it_until_they_are_on_a_branch() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    commit(&project.worktree_path(), "own.txt");
    assert_kept_for(&project, UnsavedWork::Unpushed);
    let own = head_of(&project.worktree_path(), "HEAD");
    assert!(git(&project.app(), &["branch", "kept", &own]));
    assert_eq!(remove(&project), Ok(Removed::Whole));
    assert_eq!(head_of(&project.app(), "kept"), own);
}

#[test]
fn a_head_the_author_rebased_away_since_doesnt_keep_it() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    project.rebase();
    assert!(git(&project.app(), &["fetch", "-q", "--prune", "origin"]));
    assert_eq!(remove(&project), Ok(Removed::Whole));
}

#[test]
fn the_users_branch_stays_with_its_unpushed_commits() {
    let Some(project) = Project::new() else {
        return;
    };
    let path = project.worktree_path();
    assert_eq!(project.feature().prepare(), made(&path));
    commit(&path, "own.txt");
    let own = head_of(&path, "HEAD");
    assert_eq!(remove(&project), Ok(Removed::Whole));
    assert!(!path.exists());
    assert_eq!(head_of(&project.app(), "feature"), own);
}

#[test]
fn an_unfinished_merge_or_rebase_keeps_it() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    let git_dir = locate(&project.worktree_path()).unwrap().git_dir;
    for name in IN_PROGRESS {
        let marker = git_dir.join(name);
        fs::create_dir(&marker).unwrap();
        assert_eq!(check(&project), Err(Kept::Work(UnsavedWork::Operation)));
        fs::remove_dir(&marker).unwrap();
    }
    assert!(git(&project.worktree_path(), &["bisect", "start"]));
    assert_kept_for(&project, UnsavedWork::Operation);
}

#[test]
fn a_locked_worktree_one_holding_another_and_hidden_changes_keep_it() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    let path = project.worktree_path();
    let path_text = path.to_str().unwrap();
    assert!(git(&project.app(), &["worktree", "lock", path_text]));
    assert_kept_unsure(&project);
    assert!(git(&project.app(), &["worktree", "unlock", path_text]));

    for hiding in ["skip-worktree", "assume-unchanged"] {
        let (hide, show) = (format!("--{hiding}"), format!("--no-{hiding}"));
        assert!(git(&path, &["update-index", &hide, "a.txt"]));
        fs::write(path.join("a.txt"), "local settings").unwrap();
        assert_kept_unsure(&project);
        assert!(git(&path, &["update-index", &show, "a.txt"]));
        assert!(git(&path, &["checkout", "-q", "--", "a.txt"]));
    }

    fs::write(project.app().join(".git/info/exclude"), "agents\n").unwrap();
    let nested = path.join("agents").join("one");
    let nested_text = nested.to_str().unwrap();
    let add = ["worktree", "add", "-q", "--detach", nested_text];
    assert!(git(&project.app(), &add));
    let removed = remove(&project);
    assert!(matches!(removed, Err(Kept::Unsure(_))), "{removed:?}");
    assert!(nested.join("a.txt").is_file());
}

#[test]
fn files_in_a_submodules_folder_keep_it_and_an_empty_one_doesnt() {
    let Some(project) = Project::new() else {
        return;
    };
    let path = project.worktree_path();
    assert_eq!(project.feature().prepare(), made(&path));
    let commit_id = head_of(&path, "HEAD");
    let entry = format!("160000,{commit_id},lib");
    assert!(git(
        &path,
        &["update-index", "--add", "--cacheinfo", &entry]
    ));
    assert!(git(&path, &["commit", "-q", "-m", "submodule"]));
    let folder = path.join("lib");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("notes.txt"), "mine").unwrap();
    let removed = remove(&project);
    assert!(matches!(removed, Err(Kept::Unsure(_))), "{removed:?}");
    assert!(folder.join("notes.txt").is_file());
    fs::remove_file(folder.join("notes.txt")).unwrap();
    assert_eq!(remove(&project), Ok(Removed::Whole));
}

#[test]
fn a_record_that_isnt_the_apps_worktree_touches_nothing() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    let (main, path) = (main_of(&project), project.worktree_path());
    let elsewhere = project.folder.0.join("mine");
    let add = [
        "worktree",
        "add",
        "-q",
        "--detach",
        elsewhere.to_str().unwrap(),
    ];
    assert!(git(&project.app(), &add));
    let dotted = path.join("..").join("mr-112");
    let subfolder = main.join("src");
    fs::create_dir(&subfolder).unwrap();
    let records: [(&Path, &Path, u64); 7] = [
        (&main, &elsewhere, IID),
        (&main, &main, IID),
        (&main, &path, 7),
        (&main, &dotted, IID),
        (&path, &path, IID),
        (&elsewhere, &path, IID),
        (Path::new("app"), Path::new("app-worktrees/mr-112"), IID),
    ];
    for (main, path, iid) in records {
        let removed = remove_worktree(main, path, iid);
        assert!(matches!(removed, Err(Kept::Unsure(_))), "{removed:?}");
    }
    // Named as the app does, but beside a linked worktree and beside a subfolder.
    for main in [&elsewhere, &subfolder] {
        let beside = merge_request_folder(main, IID).unwrap();
        let add = [
            "worktree",
            "add",
            "-q",
            "--detach",
            beside.to_str().unwrap(),
        ];
        assert!(git(&project.app(), &add));
        let removed = remove_worktree(main, &beside, IID);
        assert!(matches!(removed, Err(Kept::Unsure(_))), "{removed:?}");
        assert!(beside.join("a.txt").is_file());
    }
    assert!(path.join("a.txt").is_file() && elsewhere.join("a.txt").is_file());
}

#[test]
fn a_folder_git_no_longer_lists_is_left_until_the_user_deletes_it() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    let path = project.worktree_path();
    // What a removal stopped by a file in use leaves.
    fs::remove_dir_all(locate(&path).unwrap().git_dir).unwrap();
    let kept = remove(&project);
    assert!(matches!(kept, Err(Kept::Unsure(_))), "{kept:?}");
    assert!(path.join("a.txt").is_file());
    fs::remove_dir_all(&path).unwrap();
    assert_eq!(remove(&project), Ok(Removed::Whole));
}

#[cfg(windows)]
#[test]
fn a_file_in_use_leaves_a_part_that_is_never_touched_again() {
    use std::os::windows::fs::OpenOptionsExt;

    /// Others may read it, not delete it.
    const FILE_SHARE_READ: u32 = 1;

    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    let path = project.worktree_path();
    let in_use = fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path.join("b.txt"))
        .unwrap();
    assert_eq!(remove(&project), Ok(Removed::Partly));
    assert!(path.join("b.txt").exists());
    assert_eq!(app_references(&project), [""; 0]);
    drop(in_use);
    let kept = remove(&project);
    assert!(matches!(kept, Err(Kept::Unsure(_))), "{kept:?}");
    fs::remove_dir_all(&path).unwrap();
    assert_eq!(remove(&project), Ok(Removed::Whole));
}

#[test]
fn a_worktree_renamed_by_hand_keeps_its_staged_work_and_only_its_record_goes() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    let path = project.worktree_path();
    commit(&path, "own.txt");
    fs::write(path.join("a.txt"), "staged").unwrap();
    assert!(git(&path, &["add", "a.txt"]));
    fs::write(path.join("a.txt"), "later").unwrap();
    let renamed = path.with_file_name("renamed");
    fs::rename(&path, &renamed).unwrap();

    assert_eq!(check(&project), Ok(()));
    assert_eq!(remove(&project), Ok(Removed::Whole));
    assert_eq!(list_worktrees(&project.app()).unwrap().len(), 2);
    assert_eq!(app_references(&project).len(), 2);
    let repair = ["worktree", "repair", renamed.to_str().unwrap()];
    assert!(git(&project.app(), &repair));
    let staged = read(&renamed, &["show", ":a.txt"]).unwrap();
    assert_eq!(staged, "staged");
    assert!(renamed.join("own.txt").is_file());
}

#[test]
fn a_link_in_place_of_the_worktree_is_left_alone() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    let (path, moved) = (project.worktree_path(), project.folder.0.join("moved"));
    let (from, to) = (path.to_str().unwrap(), moved.to_str().unwrap());
    assert!(git(&project.app(), &["worktree", "move", from, to]));
    let _link = FolderLink::new(path, &moved);
    assert_kept_unsure(&project);
    assert!(moved.join("a.txt").is_file());
}

#[test]
fn a_folder_is_in_a_worktree_however_it_is_written() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    let path = project.worktree_path();
    let inside = path.join("src");
    fs::create_dir(&inside).unwrap();
    assert!(is_in_worktree(&path, &path) && is_in_worktree(&inside, &path));
    assert!(is_in_worktree(&inside.join("..").join("src"), &path));
    assert!(!is_in_worktree(&project.app(), &path));
    assert!(!is_in_worktree(path.parent().unwrap(), &path));
    // As a WSL shell gives it, and one deleted since.
    assert!(is_in_worktree(
        Path::new("/mnt/x/dev/App-Worktrees/mr-112/src"),
        &path
    ));
    assert!(is_in_worktree(&path.join("gone"), &path));
    assert!(!is_in_worktree(
        Path::new("/mnt/x/dev/app-worktrees/mr-1123"),
        &path
    ));
}

#[test]
fn what_links_in_ignored_folders_lead_to_stays() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    let path = project.worktree_path();
    ignore(&project, "node_modules\ndeep\n");
    let modules = project.app().join("node_modules");
    let unrelated = project.folder.0.join("unrelated");
    for folder in [&modules, &unrelated] {
        // A repository only a link leads to isn't in the worktree.
        fs::create_dir_all(folder.join(".git")).unwrap();
        fs::write(folder.join("mine.txt"), "mine").unwrap();
    }
    let deep = path.join("deep").join("er").join("still");
    let links = [
        FolderLink::new(path.join("node_modules"), &modules),
        FolderLink::new(deep.join("package"), &unrelated),
        FolderLink::new(deep.join("up"), &project.folder.0),
        FolderLink::new(deep.join("dangling"), &project.folder.0.join("gone")),
    ];
    assert_eq!(check(&project), Ok(()));
    assert!(links.iter().all(FolderLink::is_there), "only looked at");

    assert_eq!(remove(&project), Ok(Removed::Whole));
    assert!(!path.exists());
    assert!(modules.join("mine.txt").is_file() && unrelated.join("mine.txt").is_file());
    assert!(project.app().join("a.txt").is_file());
}

#[test]
fn a_locked_worktree_keeps_its_links_and_one_with_long_paths_goes() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    let path = project.worktree_path();
    ignore(&project, "node_modules\n");
    let unrelated = project.folder.0.join("unrelated");
    fs::create_dir(&unrelated).unwrap();
    fs::write(unrelated.join("mine.txt"), "mine").unwrap();
    let mut deep = path.join("node_modules");
    for _ in 0..12 {
        deep.push("a-long-folder-name-of-a-package");
    }
    let link = FolderLink::new(path.join("node_modules").join("package"), &unrelated);
    fs::create_dir_all(&deep).unwrap();
    fs::write(deep.join("index.js"), "x").unwrap();

    let path_text = path.to_str().unwrap();
    assert!(git(&project.app(), &["worktree", "lock", path_text]));
    assert_kept_unsure(&project);
    assert!(link.is_there());
    assert!(git(&project.app(), &["worktree", "unlock", path_text]));
    assert_eq!(remove(&project), Ok(Removed::Whole));
    assert!(!path.exists() && unrelated.join("mine.txt").is_file());
}

#[cfg(windows)]
#[test]
fn a_junction_in_place_of_a_tracked_folder_keeps_it_and_stays() {
    let Some(project) = Project::new() else {
        return;
    };
    let path = project.worktree_path();
    assert_eq!(project.feature().prepare(), made(&path));
    let (library, elsewhere) = (path.join("lib"), project.folder.0.join("elsewhere"));
    fs::create_dir(&library).unwrap();
    commit(&path, "lib/code.txt");
    fs::rename(&library, &elsewhere).unwrap();
    let link = FolderLink::new(library, &elsewhere);
    // Git sees the same files through it, so it finds nothing changed.
    assert!(read_status(&path).unwrap().files.is_empty());
    let removed = remove(&project);
    assert!(matches!(removed, Err(Kept::Unsure(_))), "{removed:?}");
    assert!(link.is_there() && elsewhere.join("code.txt").is_file());
}

/// Git takes a symbolic link out without following it, a junction not.
#[cfg(windows)]
#[test]
fn symbolic_links_go_and_what_they_lead_to_stays() {
    use std::os::windows::fs::{symlink_dir, symlink_file};

    let Some(project) = Project::new() else {
        return;
    };
    let path = project.worktree_path();
    assert_eq!(project.feature().prepare(), made(&path));
    let unrelated = project.folder.0.join("unrelated");
    fs::create_dir(&unrelated).unwrap();
    let mine = unrelated.join("mine.txt");
    fs::write(&mine, "mine").unwrap();
    // Making one needs a right.
    if symlink_dir(&unrelated, path.join("tracked")).is_err() {
        return;
    }
    let _tracked = FolderLink(path.join("tracked"));
    assert!(git(&path, &["config", "core.symlinks", "true"]));
    commit(&path, "c.txt");
    let listed = read(&path, &["ls-files", "--stage", "tracked"]).unwrap();
    assert!(listed.starts_with(LINK_MODE), "{listed}");
    ignore(&project, "ignored*\n");
    symlink_dir(&unrelated, path.join("ignored")).unwrap();
    let _ignored = FolderLink(path.join("ignored"));
    symlink_file(&mine, path.join("ignored.txt")).unwrap();

    assert_eq!(remove(&project), Ok(Removed::Whole));
    assert!(!path.exists() && mine.is_file());
}

#[cfg(windows)]
#[test]
fn a_link_made_since_the_links_went_stops_the_removal() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    let path = project.worktree_path();
    ignore(&project, "node_modules\n");
    let worktree = recorded(&main_of(&project), &path, IID).unwrap();
    assert_eq!(worktree.take_links_out(&[]), Ok(()));
    let link = FolderLink::new(path.join("node_modules"), &project.app());
    assert!(matches!(worktree.take_links_out(&[]), Err(Kept::Unsure(_))));
    assert!(link.is_there());
    // A folder in a link's place isn't one to take out.
    let folder = path.join("empty");
    fs::create_dir(&folder).unwrap();
    let taken = worktree.take_links_out(std::slice::from_ref(&folder));
    assert!(matches!(taken, Err(Kept::Unsure(_))) && folder.is_dir());
}

#[cfg(unix)]
#[test]
fn a_folder_that_cant_be_looked_in_keeps_it() {
    use std::os::unix::fs::PermissionsExt;

    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    ignore(&project, "closed\n");
    let closed = project.worktree_path().join("closed");
    fs::create_dir(&closed).unwrap();
    let allow = |mode| fs::set_permissions(&closed, fs::Permissions::from_mode(mode)).unwrap();
    allow(0o000);
    // Root reads it all the same.
    if fs::read_dir(&closed).is_err() {
        assert_kept_unsure(&project);
    }
    allow(0o755);
    assert_eq!(remove(&project), Ok(Removed::Whole));
}

#[test]
fn another_repository_anywhere_in_it_keeps_it_and_is_told() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    ignore(&project, "vendor\n");
    let vendor = project.worktree_path().join("vendor");
    let deep = vendor.join("a").join("b").join("c").join("clone");
    for repository in [&vendor, &vendor.join("library"), &deep] {
        fs::create_dir_all(repository).unwrap();
        assert!(git(repository, &["init", "-q"]));
        commit(repository, "unpushed.txt");
        assert_kept_for(&project, UnsavedWork::Repository);
        assert!(repository.join("unpushed.txt").is_file());
        fs::remove_dir_all(repository.join(".git")).unwrap();
    }
    // A worktree of another repository has a file there.
    fs::write(deep.join(".git"), "gitdir: /elsewhere/.git/worktrees/clone").unwrap();
    assert_kept_for(&project, UnsavedWork::Repository);
    fs::remove_file(deep.join(".git")).unwrap();
    assert_eq!(remove(&project), Ok(Removed::Whole));
}

#[test]
fn a_commit_only_the_worktrees_own_references_hold_keeps_it() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    let path = project.worktree_path();
    let start = head_of(&path, "HEAD");
    commit(&path, "own.txt");
    let own = head_of(&path, "HEAD");
    assert!(git(&path, &["update-ref", "refs/worktree/mine", &own]));
    assert!(git(&path, &["switch", "-q", "--detach", &start]));
    assert_kept_unsure(&project);
    assert_eq!(head_of(&path, "refs/worktree/mine"), own);
    assert!(git(&path, &["update-ref", "-d", "refs/worktree/mine"]));
    assert_eq!(remove(&project), Ok(Removed::Whole));
}

#[test]
fn the_users_own_worktree_made_since_at_the_same_place_is_kept() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    let path = project.worktree_path();
    let path_text = path.to_str().unwrap();
    assert!(git(&project.app(), &["worktree", "remove", path_text]));
    let add = ["worktree", "add", "-q", "-b", "mine", path_text];
    assert!(git(&project.app(), &add));
    assert_kept_unsure(&project);
    // A run that only reuses it doesn't make it the app's.
    assert!(!project.head().prepare().made);
    assert!(project.head().update().is_ok());
    assert_kept_unsure(&project);
}

#[test]
fn a_worktree_without_the_apps_mark_is_kept() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    let mark = mark_of(&project.worktree_path()).unwrap();
    let text = fs::read_to_string(&mark).unwrap();
    fs::write(&mark, "7").unwrap();
    assert_kept_unsure(&project);
    fs::remove_file(&mark).unwrap();
    assert_kept_unsure(&project);
    fs::write(&mark, text).unwrap();
    assert_eq!(remove(&project), Ok(Removed::Whole));
}

#[cfg(windows)]
#[test]
fn a_program_running_in_it_leaves_a_part_that_is_told_once() {
    let Some(project) = Project::with_head_worktree() else {
        return;
    };
    ignore(&project, "target\n");
    let target = project.worktree_path().join("target");
    fs::create_dir(&target).unwrap();
    let mut program = std::process::Command::new("ping")
        .args(["-n", "60", "127.0.0.1"])
        .current_dir(&target)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let removed = remove(&project);
    let left = target.is_dir();
    let again = remove(&project);
    let _ = program.kill();
    let _ = program.wait();
    assert_eq!((removed, left), (Ok(Removed::Partly), true));
    assert!(matches!(again, Err(Kept::Unsure(_))), "{again:?}");
    assert_eq!(list_worktrees(&project.app()).unwrap().len(), 1);
}

#[test]
fn the_user_is_told_which_worktree_is_kept_why_and_where() {
    let text = UnsavedWork::Uncommitted.text(112, Path::new("/dev/app-worktrees/mr-112"));
    assert_eq!(
        text,
        "Worktree of !112 kept: it has uncommitted changes (/dev/app-worktrees/mr-112)"
    );
    let text = UnsavedWork::Repository.text(112, Path::new("/dev/app-worktrees/mr-112"));
    assert_eq!(
        text,
        "Worktree of !112 kept: another git repository is in it (/dev/app-worktrees/mr-112)"
    );
    assert_eq!(
        partly_removed_text(112, Path::new("/dev/app-worktrees/mr-112")),
        "Worktree of !112 only partly removed: a program was using it. Delete \
         /dev/app-worktrees/mr-112 yourself."
    );
}
