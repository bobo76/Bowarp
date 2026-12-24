//! The GitLab project picker: a dialog holding the branch picker's filter list over the user's
//! projects, most recently active first, searched on GitLab as the user types (debounced, off
//! the UI thread, a newer search replacing the one running; nothing once closed, the list and
//! its search task being dropped with the dialog). A pasted project path or URL of this
//! instance is looked up directly. Enter or a click subscribes to the selected project or
//! unsubscribes from it (`gitlab_subscriptions` in `settings.json`), the dialog staying open.
//! Settings → Merge Requests and the Merge Requests page open it ([`open`]).

use std::sync::Arc;
use std::time::Duration;

use futures::FutureExt;
use futures::future::Shared;
use gpui_kit::component::list::{List, ListDelegate, ListItem, ListState};
use gpui_kit::component::{ActiveTheme, IconName, IndexPath, WindowExt};
use gpui_kit::{
    App, AppContext, AsyncWindowContext, Context, Entity, IntoElement, ParentElement, SharedString,
    Styled, Task, Window, div, px,
};
use workspace_model::gitlab::connection::{self, HttpOutcome, TestResult};
use workspace_model::gitlab::projects::{self, Project, ProjectQuery};

use crate::gitlab_connection::{self, Fetch};
use crate::{gitlab_token, merge_request_poller, settings_file};

#[cfg(test)]
mod tests;

const TITLE: &str = "Subscribe to GitLab projects";
const PLACEHOLDER: &str = "Search your projects, or paste a project's path or URL";
/// The pause after the last key before searching: one request per typing burst.
const DEBOUNCE: Duration = Duration::from_millis(300);
const PICKER_WIDTH: f32 = 520.;
const PICKER_LIST_HEIGHT: f32 = 360.;

/// The token read once when the picker opens, shared by its searches.
type SharedToken = Shared<Task<Result<Option<Arc<str>>, String>>>;

/// What the last search found.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Found {
    /// The first search runs.
    Searching,
    Projects(Vec<Project>),
    /// No project at the pasted path, or one the user can't see.
    Missing(String),
    /// A pasted URL of another server.
    OtherInstance,
    Failed(String),
}

/// The picker's list: the projects found, each checked when subscribed.
pub struct ProjectDelegate {
    url: Arc<str>,
    token: SharedToken,
    fetch: Fetch,
    found: Found,
    /// A search is pending or running: the rows shown are about to be replaced.
    searching: bool,
    selected: Option<IndexPath>,
}

impl ProjectDelegate {
    fn new(url: Arc<str>, cx: &mut App) -> Self {
        let read = gitlab_token::read_fresh(url.clone(), cx);
        let token = cx.spawn(async move |_| read.await.map(|token| token.map(Arc::from)));
        Self {
            url,
            token: token.shared(),
            fetch: gitlab_connection::fetcher(cx),
            found: Found::Searching,
            searching: false,
            selected: None,
        }
    }

    fn projects(&self) -> &[Project] {
        match &self.found {
            Found::Projects(projects) => projects,
            _ => &[],
        }
    }

    /// The text shown when no project is listed.
    fn empty_text(&self) -> String {
        match &self.found {
            Found::Projects(_) => "No project matches.".to_owned(),
            Found::Missing(path) => format!("No project at {path}, or you can't see it."),
            Found::OtherInstance => format!("Not a project of {}.", self.url),
            Found::Failed(error) => format!("Couldn't search GitLab: {error}"),
            Found::Searching => String::new(),
        }
    }
}

/// Open the picker over the window for the GitLab URL set, unless none is set or a dialog is
/// open. The keyboard goes to its filter and back where it was when it closes.
pub fn open(window: &mut Window, cx: &mut App) {
    open_list(window, cx);
}

/// [`open`], giving the list shown, if it opened.
fn open_list(window: &mut Window, cx: &mut App) -> Option<Entity<ListState<ProjectDelegate>>> {
    let url: Arc<str> = settings_file::settings(cx).gitlab_url.as_str().into();
    if url.is_empty() || window.has_active_dialog(cx) {
        return None;
    }
    let delegate = ProjectDelegate::new(url, cx);
    let list = cx.new(|cx| ListState::new(delegate, window, cx).searchable(true));
    show_dialog(list.clone(), window, cx);
    list.update(cx, |list, cx| {
        list.set_query("", window, cx);
        list.focus(window, cx);
    });
    Some(list)
}

/// The dialog holding `list`, which it keeps (and its search task) until it closes.
fn show_dialog(list: Entity<ListState<ProjectDelegate>>, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, _, _| {
        dialog.title(TITLE).w(px(PICKER_WIDTH)).child(
            List::new(&list)
                .search_placeholder(PLACEHOLDER)
                .max_h(px(PICKER_LIST_HEIGHT)),
        )
    });
}

/// What to ask GitLab for `query`, or what it gives without asking.
fn request(query: &ProjectQuery) -> Result<String, Found> {
    match query {
        ProjectQuery::Search(text) => Ok(projects::search_path(text)),
        ProjectQuery::Lookup(path) => Ok(projects::lookup_path(path)),
        ProjectQuery::OtherInstance => Err(Found::OtherInstance),
    }
}

/// The token read, or why there is none to send.
async fn token(read: SharedToken, url: &str) -> Result<Arc<str>, Found> {
    let failed = |result| Found::Failed(connection::result_line(&result, url).text);
    match read.await {
        Ok(Some(token)) => Ok(token),
        Ok(None) => Err(failed(TestResult::NoToken)),
        Err(error) => Err(failed(TestResult::StoreUnavailable(error))),
    }
}

/// A search, once its pause ended: the request runs off the UI thread.
struct Search {
    url: Arc<str>,
    token: SharedToken,
    fetch: Fetch,
    query: ProjectQuery,
}

impl Search {
    async fn run(self, cx: &AsyncWindowContext) -> Found {
        let path = match request(&self.query) {
            Ok(path) => path,
            Err(found) => return found,
        };
        let token = match token(self.token, &self.url).await {
            Ok(token) => token,
            Err(found) => return found,
        };
        let (url, fetch) = (self.url.clone(), self.fetch);
        let outcome = cx
            .background_spawn(async move { fetch(&url, &path, &token) })
            .await;
        found(outcome, &self.query, &self.url)
    }
}

/// What GitLab's answer to `query` (a search or a lookup of a path) means.
fn found(outcome: HttpOutcome, query: &ProjectQuery, url: &str) -> Found {
    let ProjectQuery::Lookup(path) = query else {
        return projects::search_answer(outcome, url).map_or_else(Found::Failed, Found::Projects);
    };
    match projects::lookup_answer(outcome, url) {
        Ok(Some(project)) => Found::Projects(vec![project]),
        Ok(None) => Found::Missing(path.clone()),
        Err(error) => Found::Failed(error),
    }
}

/// The pause before searching `query`: none for the list shown on opening.
fn pause(query: &ProjectQuery) -> Duration {
    match query {
        ProjectQuery::Search(text) if text.is_empty() => Duration::ZERO,
        _ => DEBOUNCE,
    }
}

/// Show what a search found, the first row selected, and take the paths it reports for
/// subscribed projects (renamed or moved).
fn show_found(
    list: &mut ListState<ProjectDelegate>,
    found: Found,
    window: &mut Window,
    cx: &mut Context<ListState<ProjectDelegate>>,
) {
    let delegate = list.delegate_mut();
    delegate.found = found;
    delegate.searching = false;
    refresh_paths(&delegate.url.clone(), delegate.projects(), cx);
    let first = (!list.delegate().projects().is_empty()).then(|| IndexPath::new(0));
    list.set_selected_index(first, window, cx);
    cx.notify();
}

/// Save the new paths `found` gives subscribed projects of `url`, if any.
fn refresh_paths(url: &str, found: &[Project], cx: &mut App) {
    let subscriptions = &settings_file::settings(cx).gitlab_subscriptions;
    if !subscriptions.has_new_paths(url, found) {
        return;
    }
    let found = found.to_vec();
    settings_file::update(cx, |settings| {
        settings.gitlab_subscriptions.refresh_paths(url, &found)
    });
}

impl ListDelegate for ProjectDelegate {
    type Item = ListItem;

    /// Search after a pause; the list drops the previous search task, cancelling it.
    fn perform_search(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        let query = projects::project_query(query, &self.url);
        self.searching = true;
        let delay = pause(&query);
        let search = Search {
            url: self.url.clone(),
            token: self.token.clone(),
            fetch: self.fetch.clone(),
            query,
        };
        cx.spawn_in(window, async move |list, cx| {
            cx.background_executor().timer(delay).await;
            let found = search.run(cx).await;
            let _ = list.update_in(cx, |list, window, cx| show_found(list, found, window, cx));
        })
    }

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.projects().len()
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let project = self.projects().get(ix.row)?;
        let subscriptions = &settings_file::settings(cx).gitlab_subscriptions;
        let subscribed = subscriptions.is_subscribed(&self.url, project.id);
        let id = SharedString::from(format!("gitlab-project-{}", ix.row));
        Some(
            ListItem::new(id)
                .check_icon(IconName::Check)
                .confirmed(subscribed)
                .child(div().min_w_0().truncate().child(project.path.clone())),
        )
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        div()
            .p_2()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(self.empty_text())
    }

    fn loading(&self, _: &App) -> bool {
        self.found == Found::Searching
    }

    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
        self.selected = ix;
    }

    /// Enter or a click: subscribe to the project or unsubscribe from it; the picker stays.
    fn confirm(&mut self, _: bool, _: &mut Window, cx: &mut Context<ListState<Self>>) {
        if self.searching {
            return;
        }
        let Some(project) = self.selected.and_then(|ix| self.projects().get(ix.row)) else {
            return;
        };
        let (url, project) = (self.url.clone(), project.clone());
        let subscriptions = &settings_file::settings(cx).gitlab_subscriptions;
        let shown = subscriptions.is_subscribed(&url, project.id);
        if !shown {
            merge_request_poller::subscribe(&url, project, cx);
            return;
        }
        settings_file::update(cx, |settings| {
            settings.gitlab_subscriptions.remove(&url, project.id)
        });
    }
}
