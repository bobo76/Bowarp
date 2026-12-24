use std::fs;

use super::*;
use crate::git::tests::{TempDir, git, init_repo};

/// A bare "origin" with `main` and `feature` (one commit ahead), and a clone of it on `main`.
pub fn origin_and_clone() -> Option<(TempDir, TempDir)> {
    let work = init_repo()?;
    commit(&work.0, "a.txt");
    assert!(git(&work.0, &["switch", "-q", "-c", "feature"]));
    commit(&work.0, "b.txt");
    let origin = TempDir::new();
    let bare = [
        "clone",
        "-q",
        "--bare",
        work.0.to_str()?,
        origin.0.to_str()?,
    ];
    fs::remove_dir_all(&origin.0).unwrap();
    assert!(git(&work.0, &bare));
    let clone = TempDir::new();
    fs::remove_dir_all(&clone.0).unwrap();
    let args = [
        "clone",
        "-q",
        "-b",
        "main",
        origin.0.to_str()?,
        clone.0.to_str()?,
    ];
    assert!(git(&work.0, &args));
    assert!(git(&clone.0, &["config", "core.hooksPath", ".no-hooks"]));
    Some((origin, clone))
}

/// Add and commit file `name` in `repo`.
pub fn commit(repo: &Path, name: &str) {
    fs::write(repo.join(name), format!("{name}\n")).unwrap();
    assert!(git(repo, &["add", "."]));
    assert!(git(repo, &["commit", "-q", "-m", name]));
}

pub fn head_of(repo: &Path, reference: &str) -> String {
    let output = std::process::Command::new("git")
        .args(["rev-parse", reference])
        .current_dir(repo)
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn current_branch(root: &Path) -> String {
    read_status(root).unwrap().branch.unwrap_or_default()
}

/// Push a new commit adding file `name` to `origin`'s `feature` from another clone.
pub fn advance_origin_feature(origin: &TempDir, name: &str) {
    let other = TempDir::new();
    fs::remove_dir_all(&other.0).unwrap();
    let args = [
        "clone",
        "-q",
        "-b",
        "feature",
        origin.0.to_str().unwrap(),
        other.0.to_str().unwrap(),
    ];
    assert!(git(&origin.0, &args));
    commit(&other.0, name);
    assert!(git(&other.0, &["push", "-q", "origin", "feature"]));
}

#[test]
fn without_a_local_branch_one_tracking_origins_is_made() {
    let Some((_origin, clone)) = origin_and_clone() else {
        return;
    };
    assert_eq!(
        check_out_branch(&clone.0, "feature"),
        Checkout {
            ran: true,
            error: None
        }
    );
    assert_eq!(current_branch(&clone.0), "feature");
    assert!(clone.0.join("b.txt").is_file());
    let upstream = head_of(&clone.0, "feature@{upstream}");
    assert_eq!(upstream, head_of(&clone.0, "origin/feature"));
}

#[test]
fn an_existing_tracking_branch_is_switched_to_and_fast_forwarded() {
    let Some((origin, clone)) = origin_and_clone() else {
        return;
    };
    assert!(git(&clone.0, &["switch", "-q", "feature"]));
    assert!(git(&clone.0, &["switch", "-q", "main"]));
    advance_origin_feature(&origin, "c.txt");
    assert_eq!(check_out_branch(&clone.0, "feature").error, None);
    assert_eq!(current_branch(&clone.0), "feature");
    assert!(clone.0.join("c.txt").is_file(), "fast-forwarded");

    // Already on it: fetched and fast-forwarded again.
    advance_origin_feature(&origin, "d.txt");
    assert_eq!(check_out_branch(&clone.0, "feature").error, None);
    assert_eq!(head_of(&clone.0, "HEAD"), head_of(&origin.0, "feature"));
}

#[test]
fn an_ignored_file_the_branch_tracks_is_replaced_as_git_does_by_default() {
    let Some((origin, clone)) = origin_and_clone() else {
        return;
    };
    let exclude = clone.0.join(".git").join("info").join("exclude");
    fs::write(exclude, "b.txt\nc.txt\n").unwrap();
    let replaced = |name: &str| {
        fs::write(clone.0.join(name), "mine").unwrap();
        assert_eq!(check_out_branch(&clone.0, "feature").error, None);
        fs::read_to_string(clone.0.join(name)).unwrap() != "mine"
    };
    assert!(replaced("b.txt"), "by the switch");
    advance_origin_feature(&origin, "c.txt");
    assert!(replaced("c.txt"), "by the fast-forward");
}

#[test]
fn a_local_branch_tracking_something_else_is_refused() {
    let Some((_origin, clone)) = origin_and_clone() else {
        return;
    };
    assert!(git(
        &clone.0,
        &["branch", "-q", "--no-track", "feature", "main"]
    ));
    let checkout = check_out_branch(&clone.0, "feature");
    assert!(!checkout.ran);
    let error = checkout.error.unwrap();
    assert!(error.contains("doesn't track origin/feature"), "{error}");
    assert!(!error.contains("under Local"), "{error}");
    assert_eq!(current_branch(&clone.0), "main");
}

#[test]
fn a_local_branch_that_diverged_from_origin_is_refused_before_switching() {
    let Some((origin, clone)) = origin_and_clone() else {
        return;
    };
    assert!(git(&clone.0, &["switch", "-q", "feature"]));
    commit(&clone.0, "local.txt");
    assert!(git(&clone.0, &["switch", "-q", "main"]));
    advance_origin_feature(&origin, "c.txt");
    let before = head_of(&clone.0, "feature");
    let checkout = check_out_branch(&clone.0, "feature");
    assert!(!checkout.ran);
    let error = checkout.error.unwrap();
    assert!(
        error.contains("feature has diverged from origin/feature"),
        "{error}"
    );
    assert_eq!(current_branch(&clone.0), "main", "nothing switched");
    assert_eq!(head_of(&clone.0, "feature"), before, "nothing reset");
}

#[test]
fn a_local_branch_ahead_of_origin_is_switched_to() {
    let Some((_origin, clone)) = origin_and_clone() else {
        return;
    };
    assert!(git(&clone.0, &["switch", "-q", "feature"]));
    commit(&clone.0, "local.txt");
    assert!(git(&clone.0, &["switch", "-q", "main"]));
    assert_eq!(check_out_branch(&clone.0, "feature").error, None);
    assert_eq!(current_branch(&clone.0), "feature");
    assert!(clone.0.join("local.txt").is_file(), "local commit kept");
}

#[test]
fn a_working_tree_with_changes_is_refused_before_any_fetch() {
    let Some((_origin, clone)) = origin_and_clone() else {
        return;
    };
    fs::write(clone.0.join("new.txt"), "x").unwrap();
    assert!(git(
        &clone.0,
        &["update-ref", "-d", "refs/remotes/origin/feature"]
    ));
    let checkout = check_out_branch(&clone.0, "feature");
    assert_eq!(
        checkout,
        Checkout::refused(
            "Commit or discard your 1 changed file first: switching branches needs a clean \
             working tree."
                .to_string()
        )
    );
    let fetched = ["rev-parse", "--verify", "-q", "refs/remotes/origin/feature"];
    assert!(!git(&clone.0, &fetched), "no fetch");
    assert!(clone.0.join("new.txt").is_file(), "nothing discarded");
}

#[test]
fn a_branch_origin_lacks_fails_the_fetch() {
    let Some((_origin, clone)) = origin_and_clone() else {
        return;
    };
    let checkout = check_out_branch(&clone.0, "gone");
    assert!(!checkout.ran);
    let error = checkout.error.unwrap();
    assert!(
        error.starts_with("Couldn't fetch gone from origin: "),
        "{error}"
    );
    assert_eq!(current_branch(&clone.0), "main");
}

#[test]
fn branch_names_git_would_take_otherwise_are_refused() {
    for good in ["feature", "fix/login-2", "v1.2"] {
        assert!(is_branch_name(good), "{good}");
    }
    let bad = [
        "", "-f", "a..b", "a b", "a:b", "x~1", "a^", "a?", "a*", "a[", "a\\b", "a/.b", "a//b",
        "a.", "a.lock", "a@{1}", "a\u{7}",
    ];
    for name in bad {
        assert!(!is_branch_name(name), "{name:?}");
    }
    let Some(repo) = init_repo() else {
        return;
    };
    assert_eq!(
        check_out_branch(&repo.0, "-f").error.as_deref(),
        Some("\"-f\" is not a branch name git accepts.")
    );
}

#[test]
fn putty_clients_get_their_own_non_interactive_flag() {
    assert_eq!(batch_mode(Some("plink -i k")), "plink -i k -batch");
    let quoted = batch_mode(Some("\"C:/Program Files/PuTTY/PLINK.EXE\" -agent"));
    assert_eq!(quoted, "\"C:/Program Files/PuTTY/PLINK.EXE\" -agent -batch");
    assert_eq!(
        batch_mode(Some("C:\\PuTTY\\plink.exe")),
        "C:\\PuTTY\\plink.exe -batch"
    );
    assert_eq!(batch_mode(Some("TortoisePlink.exe")), "TortoisePlink.exe");
    assert_eq!(
        batch_mode(Some("/usr/bin/ssh -p 2")),
        "/usr/bin/ssh -p 2 -o BatchMode=yes"
    );
}

#[test]
fn the_repositorys_ssh_command_runs_in_batch_mode() {
    if std::env::var_os("GIT_SSH_COMMAND").is_some() {
        return;
    }
    let Some(repo) = init_repo() else {
        return;
    };
    assert!(git(&repo.0, &["config", "core.sshCommand", "ssh -i key"]));
    assert_eq!(
        ssh_command(&repo.0).as_deref(),
        Some("ssh -i key -o BatchMode=yes")
    );
}

#[test]
fn ssh_runs_in_batch_mode_keeping_the_users_command() {
    assert_eq!(batch_mode(None), "ssh -o BatchMode=yes");
    assert_eq!(
        batch_mode(Some("ssh -i ~/.ssh/work\n")),
        "ssh -i ~/.ssh/work -o BatchMode=yes"
    );
}
