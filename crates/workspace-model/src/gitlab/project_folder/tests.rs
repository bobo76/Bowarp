use std::fs;

use super::*;
use crate::git::tests::{TempDir, git, init_repo};
use crate::gitlab::projects::remote_project;

const URL: &str = "https://gitlab.example.com";

#[test]
fn ssh_and_https_remotes_of_this_instance_name_their_project() {
    for remote in [
        "git@gitlab.example.com:group/sub/app.git",
        "git@GitLab.Example.com:group/sub/app",
        "ssh://git@gitlab.example.com:2222/group/sub/app.git",
        "https://gitlab.example.com/group/sub/app.git",
        "https://oauth2:secret@gitlab.example.com/group/sub/app",
        "http://gitlab.example.com/group/sub/app/",
    ] {
        assert_eq!(
            remote_project(remote, URL).as_deref(),
            Some("group/sub/app"),
            "{remote}"
        );
        assert!(is_project_remote(remote, URL, "Group/Sub/App"), "{remote}");
    }
}

#[test]
fn other_servers_and_local_remotes_name_no_project_here() {
    for remote in [
        "git@github.com:group/app.git",
        "https://gitlab.other.com/group/app.git",
        "ssh://git@github.com/group/app.git",
        "/srv/git/group/app.git",
        "../group/app",
        "file:///srv/git/group/app.git",
        "C:\\repos\\group\\app",
    ] {
        assert_eq!(remote_project(remote, URL), None, "{remote}");
    }
    assert!(!is_project_remote(
        "git@gitlab.example.com:group/other.git",
        URL,
        "group/app"
    ));
}

#[test]
fn an_instance_with_a_port_or_a_subpath_matches_on_its_host() {
    let remote = "https://gitlab.example.com:8443/group/app.git";
    assert!(is_project_remote(
        remote,
        "https://gitlab.example.com:8443",
        "group/app"
    ));
    let ssh = "git@gitlab.example.com:group/app.git";
    assert!(is_project_remote(
        ssh,
        "https://gitlab.example.com/gitlab",
        "group/app"
    ));
}

#[test]
fn a_shown_remote_drops_its_credentials() {
    assert_eq!(
        shown_remote(" https://oauth2:glpat-x@gitlab.example.com/g/app.git "),
        "https://gitlab.example.com/g/app.git"
    );
    assert_eq!(
        shown_remote("git@github.com:g/app.git"),
        "git@github.com:g/app.git"
    );
}

fn repo_with_origin(origin: Option<&str>) -> Option<TempDir> {
    let repo = init_repo()?;
    if let Some(origin) = origin {
        assert!(git(&repo.0, &["remote", "add", "origin", origin]));
    }
    Some(repo)
}

/// `path` as git prints a top folder (symlinks in the temp dir resolved).
fn top(path: &Path) -> PathBuf {
    git::locate(path).unwrap().root
}

#[test]
fn a_folder_is_checked_against_the_project() {
    let missing = std::env::temp_dir().join("workspace-model-no-such-folder-x");
    assert_eq!(
        check_folder(&missing, URL, "group/app"),
        FolderCheck::NotFound
    );
    let Some(repo) = repo_with_origin(Some("git@gitlab.example.com:group/app.git")) else {
        return;
    };
    let nested = repo.0.join("src");
    fs::create_dir_all(&nested).unwrap();
    assert_eq!(
        check_folder(&nested, URL, "group/app"),
        FolderCheck::Repository(top(&repo.0)),
        "a folder inside gives the top folder"
    );
    assert_eq!(
        check_folder(&repo.0, URL, "group/other"),
        FolderCheck::OtherOrigin(Some("group/app".to_owned()))
    );
    let fork = repo_with_origin(Some("https://me:pw@github.com/me/app.git")).unwrap();
    assert_eq!(
        check_folder(&fork.0, URL, "group/app"),
        FolderCheck::OtherOrigin(Some("https://github.com/me/app.git".to_owned()))
    );
    let bare = repo_with_origin(None).unwrap();
    assert_eq!(
        check_folder(&bare.0, URL, "group/app"),
        FolderCheck::OtherOrigin(None)
    );
    let plain = TempDir::new();
    assert_eq!(
        check_folder(&plain.0, URL, "group/app"),
        FolderCheck::NotRepository
    );
}

#[test]
fn check_lines_warn_except_for_the_repository() {
    let missing = FolderCheck::NotFound.line();
    assert_eq!(
        (missing.tone, missing.text.as_str()),
        (Tone::Problem, "Folder not found")
    );
    let other = FolderCheck::OtherOrigin(Some("g/x".to_owned())).line();
    assert_eq!(other.text, "Its origin is g/x, not this project");
    assert_eq!(other.details.as_deref(), Some(other.text.as_str()));
    let found = FolderCheck::Repository(PathBuf::from("/src/app")).line();
    assert_eq!((found.tone, found.text.as_str()), (Tone::Fine, "/src/app"));
}

#[test]
fn the_suggestion_line_counts_the_others_and_lists_all_in_the_tooltip() {
    let one = Suggestion {
        folder: PathBuf::from("/src/app"),
        others: Vec::new(),
    };
    assert_eq!(one.line().text, "Open in a tab: /src/app");
    let three = Suggestion {
        others: vec![PathBuf::from("/b"), PathBuf::from("/c")],
        ..one
    };
    let line = three.line();
    assert_eq!(line.tone, Tone::Neutral);
    assert_eq!(line.text, "Open in a tab: /src/app and 2 others");
    assert_eq!(line.details.as_deref(), Some("/src/app\n/b\n/c"));
}

#[test]
fn open_repositories_are_listed_once_in_order() {
    let Some(first) = repo_with_origin(Some("git@gitlab.example.com:group/app.git")) else {
        return;
    };
    let second = repo_with_origin(None).unwrap();
    let plain = TempDir::new();
    let inside = first.0.join("docs");
    fs::create_dir_all(&inside).unwrap();
    let folders = [
        second.0.clone(),
        plain.0.clone(),
        first.0.clone(),
        inside.clone(),
        second.0.clone(),
    ];
    let repos = repo_origins(&folders);
    assert_eq!(
        repos,
        [
            RepoOrigin {
                top: top(&second.0),
                origin: None
            },
            RepoOrigin {
                top: top(&first.0),
                origin: Some("git@gitlab.example.com:group/app.git".to_owned())
            },
        ]
    );
    let tops = repo_tops(&[plain.0.clone(), inside]);
    assert_eq!(tops, [None, Some(top(&first.0))]);
}

fn origin(top: &str, origin: &str) -> RepoOrigin {
    RepoOrigin {
        top: PathBuf::from(top),
        origin: Some(origin.to_owned()),
    }
}

#[test]
fn the_suggestion_is_the_first_matching_repository_then_the_others() {
    let repos = [
        origin("/src/fork", "git@github.com:me/app.git"),
        origin("/src/app", "git@gitlab.example.com:group/app.git"),
        RepoOrigin {
            top: PathBuf::from("/src/none"),
            origin: None,
        },
        origin("/src/app-2", "https://gitlab.example.com/group/app"),
    ];
    assert_eq!(
        suggestion(&repos, URL, "group/app"),
        Some(Suggestion {
            folder: PathBuf::from("/src/app"),
            others: vec![PathBuf::from("/src/app-2")],
        })
    );
    assert_eq!(suggestion(&repos, URL, "group/other"), None);
}

fn tab(tab: u64, group: Option<char>, top: Option<&str>) -> TabRepo<u64, char> {
    TabRepo {
        tab,
        group,
        top: top.map(PathBuf::from),
    }
}

#[test]
fn a_run_follows_the_selected_tab_when_it_is_in_the_repository() {
    let tabs = [
        tab(1, Some('a'), Some("/src/app")),
        tab(2, None, Some("/src/app")),
    ];
    assert_eq!(tab_to_follow(&tabs, Some(2), Path::new("/src/app")), None);
}

#[test]
fn else_it_goes_after_the_repositorys_last_tab_in_the_first_ones_group() {
    let tabs = [
        tab(1, None, Some("/src/other")),
        tab(2, Some('a'), Some("/src/app")),
        tab(3, Some('a'), None),
        tab(4, Some('a'), Some("/src/app")),
        tab(5, Some('b'), Some("/src/app")),
        tab(6, None, Some("/src/app")),
    ];
    assert_eq!(
        tab_to_follow(&tabs, Some(1), Path::new("/src/app")),
        Some(4)
    );
    assert_eq!(tab_to_follow(&tabs, None, Path::new("/src/app")), Some(4));
    let ungrouped = [
        tab(1, None, Some("/src/app")),
        tab(2, Some('a'), Some("/src/app")),
        tab(3, None, Some("/src/app")),
        tab(4, None, Some("/src/other")),
    ];
    assert_eq!(
        tab_to_follow(&ungrouped, Some(4), Path::new("/src/app")),
        Some(3)
    );
}

#[test]
fn tabs_in_the_repositorys_merge_request_worktrees_count_as_its_own() {
    let mut tabs = [
        tab(1, None, Some("/src/other")),
        tab(2, Some('a'), Some("/src/app-worktrees/mr-112")),
        tab(3, Some('a'), Some("/src/app-worktrees-old")),
        tab(4, None, None),
    ];
    let repo = Path::new("/src/app");
    count_worktrees_as(&mut tabs, Path::new("/src/app-worktrees"), repo);
    let tops = tabs.each_ref().map(|tab| tab.top.as_deref());
    let other = Some(Path::new("/src/other"));
    let old = Some(Path::new("/src/app-worktrees-old"));
    assert_eq!(tops, [other, Some(repo), old, None]);
    assert_eq!(tab_to_follow(&tabs, Some(1), repo), Some(2));
    assert_eq!(tab_to_follow(&tabs, Some(2), repo), None);
}

#[test]
fn with_no_tab_in_the_repository_the_selected_tab_decides() {
    let tabs = [
        tab(1, Some('a'), Some("/src/other")),
        tab(2, None, None),
        tab(3, None, Some("/src/app-worktree")),
    ];
    assert_eq!(tab_to_follow(&tabs, Some(1), Path::new("/src/app")), None);
}
