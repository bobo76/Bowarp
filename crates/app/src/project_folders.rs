//! The subscribed projects' folders as Settings → Merge Requests shows them
//! (docs/ux-decisions.md "Merge Requests page", the project folder entries): each folder set
//! is checked, and for a project without one the open tabs' repositories whose `origin` is it
//! are suggested. [`refresh`] runs that off the UI thread when the settings show and when the
//! subscriptions or their folders change (not when a tab changes folder); observers (the
//! settings pane) redraw on each change.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::{App, AppContext, Global, Task};
use workspace_model::gitlab::project_folder::{
    self, FolderCheck, RepoOrigin, Suggestion, check_folder, repo_origins,
};
use workspace_model::gitlab::projects::Project;

use crate::settings_file;

/// What a subscription row says about its folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderState {
    /// The folder set, checked.
    Checked(FolderCheck),
    /// No folder set: the open tabs' repositories of the project.
    Suggested(Suggestion),
}

/// Keys a state: the project's id and the folder it was found for (none: the suggestion).
type StateKey = (u64, Option<String>);

/// What one refresh looks at.
#[derive(Debug, PartialEq, Eq)]
struct Request {
    url: String,
    projects: Vec<Project>,
    /// The local tabs' folders, the selected tab's first, then in sidebar order.
    tab_folders: Vec<PathBuf>,
}

#[derive(Default)]
pub struct ProjectFolders {
    /// The last refresh's request: [`refresh_if_changed`] runs only when its subscriptions differ.
    asked: Option<Arc<Request>>,
    states: HashMap<StateKey, FolderState>,
    /// The refresh running; dropping it (a newer request) cancels it.
    task: Option<Task<()>>,
}

impl Global for ProjectFolders {}

/// Check the subscriptions' folders and find suggestions among `tab_folders` (the selected
/// tab's first, then in sidebar order): the page shown again, folders may have changed on disk.
pub fn refresh(tab_folders: impl FnOnce(&App) -> Vec<PathBuf>, cx: &mut App) {
    let (url, projects) = subscriptions(cx);
    start(request(url, projects, tab_folders(cx)), cx);
}

/// [`refresh`], unless the subscriptions and their folders are those of the last one: the
/// tabs' folders are read (the closure runs) only when they differ.
pub fn refresh_if_changed(tab_folders: impl FnOnce(&App) -> Vec<PathBuf>, cx: &mut App) {
    let (url, projects) = subscriptions(cx);
    let asked = cx
        .try_global::<ProjectFolders>()
        .and_then(|f| f.asked.as_deref());
    if asked.is_some_and(|asked| asked.url == url && asked.projects == projects) {
        return;
    }
    start(request(url, projects, tab_folders(cx)), cx);
}

/// The GitLab URL and its subscriptions now.
fn subscriptions(cx: &App) -> (String, Vec<Project>) {
    let settings = settings_file::settings(cx);
    let url = settings.gitlab_url.clone();
    let projects = settings.gitlab_subscriptions.projects(&url).to_vec();
    (url, projects)
}

fn request(url: String, projects: Vec<Project>, tab_folders: Vec<PathBuf>) -> Request {
    Request {
        url,
        projects,
        tab_folders,
    }
}

/// Run `request` off the UI thread, replacing (cancelling) a running one.
fn start(request: Request, cx: &mut App) {
    let request = Arc::new(request);
    cx.default_global::<ProjectFolders>().asked = Some(request.clone());
    let task = cx.spawn(async move |cx| {
        let states = cx
            .background_spawn(async move { find_states(&request) })
            .await;
        cx.update(|cx| {
            let folders = cx.global_mut::<ProjectFolders>();
            folders.states = states;
            folders.task = None;
        });
    });
    cx.global_mut::<ProjectFolders>().task = Some(task);
}

/// Each subscription's state. Runs `git`: off the UI thread.
fn find_states(request: &Request) -> HashMap<StateKey, FolderState> {
    let unset = request
        .projects
        .iter()
        .any(|project| project.folder.is_none());
    let repos = if unset {
        repo_origins(&request.tab_folders)
    } else {
        Vec::new()
    };
    request
        .projects
        .iter()
        .filter_map(|project| {
            let state = project_state(project, &repos, request)?;
            Some(((project.id, project.folder.clone()), state))
        })
        .collect()
}

/// One subscription's state: its folder checked, or the suggestion among `repos`.
fn project_state(
    project: &Project,
    repos: &[RepoOrigin],
    request: &Request,
) -> Option<FolderState> {
    match &project.folder {
        Some(folder) => Some(FolderState::Checked(check_folder(
            Path::new(folder),
            &request.url,
            &project.path,
        ))),
        None => project_folder::suggestion(repos, &request.url, &project.path)
            .map(FolderState::Suggested),
    }
}

/// What the last refresh found for project `id` with `folder` set (none: its suggestion).
pub fn state(id: u64, folder: Option<&str>, cx: &App) -> Option<FolderState> {
    let folders = cx.try_global::<ProjectFolders>()?;
    let key = (id, folder.map(str::to_owned));
    folders.states.get(&key).cloned()
}

/// Whether a refresh is running.
pub fn checking(cx: &App) -> bool {
    cx.try_global::<ProjectFolders>()
        .is_some_and(|folders| folders.task.is_some())
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use gpui_kit::TestAppContext;
    use workspace_model::gitlab::project_folder::FolderCheck;

    use super::*;

    const URL: &str = "https://gitlab.example.com";

    /// A git repository in a new temp folder whose origin is `group/app` on `URL`; `None`
    /// without git.
    fn repo(name: &str) -> Option<PathBuf> {
        let dir = std::env::temp_dir().join(format!("agentws-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let git = |args: &[&str]| {
            Command::new("git")
                .args(args)
                .current_dir(&dir)
                .output()
                .is_ok_and(|output| output.status.success())
        };
        let origin = "https://gitlab.example.com/group/app.git";
        (git(&["init", "-q"]) && git(&["remote", "add", "origin", origin])).then_some(dir)
    }

    fn top(dir: &Path) -> PathBuf {
        workspace_model::git::locate(dir).unwrap().root
    }

    #[gpui::test]
    fn a_refresh_checks_set_folders_and_suggests_open_repositories(cx: &mut TestAppContext) {
        let Some(dir) = repo("project-folders") else {
            return;
        };
        cx.update(|cx| {
            settings_file::init_in_memory(cx);
            settings_file::update(cx, |settings| {
                settings.gitlab_url = URL.to_owned();
                let subscriptions = &mut settings.gitlab_subscriptions;
                subscriptions.subscribe(URL, Project::new(1, "group/lib"));
                subscriptions.subscribe(URL, Project::new(2, "group/app"));
                subscriptions.set_folder(URL, 1, &dir.to_string_lossy());
            });
            refresh_if_changed(|_| vec![dir.join("missing"), dir.clone()], cx);
            assert!(checking(cx));
        });
        cx.run_until_parked();
        let folder = dir.to_string_lossy().into_owned();
        cx.update(|cx| {
            assert!(!checking(cx));
            assert_eq!(
                state(1, Some(&folder), cx),
                Some(FolderState::Checked(FolderCheck::OtherOrigin(Some(
                    "group/app".to_owned()
                ))))
            );
            assert_eq!(state(1, None, cx), None, "keyed by the folder checked");
            assert_eq!(
                state(2, None, cx),
                Some(FolderState::Suggested(Suggestion {
                    folder: top(&dir),
                    others: Vec::new(),
                }))
            );
            // The same request again runs nothing; a forced one does.
            let tabs = |_: &App| vec![dir.join("missing"), dir.clone()];
            refresh_if_changed(
                |_| panic!("the tabs' folders are read only for a change"),
                cx,
            );
            assert!(!checking(cx));
            refresh(tabs, cx);
            assert!(checking(cx));
        });
        cx.run_until_parked();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
