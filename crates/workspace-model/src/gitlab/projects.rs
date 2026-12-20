//! Subscribing to GitLab projects: the project picker's requests and what GitLab answers to
//! them, what a pasted project path or URL names, and the subscriptions as `settings.json`
//! keeps them, per instance URL, each by project id (it survives renames) with its path for
//! display.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use super::connection::{self, HttpOutcome};

/// The projects one search lists, most recently active first: typing narrows them.
pub const PAGE_SIZE: usize = 50;
const PROJECTS_PATH: &str = "/api/v4/projects";
/// The user's projects, most recently active first, with only the fields the picker reads; a
/// search matches their group's path too.
const SEARCH_PARAMETERS: &str =
    "membership=true&simple=true&order_by=last_activity_at&search_namespaces=true";
const SCHEME_SEPARATOR: &str = "://";
/// Where a project URL's own path ends: GitLab's pages under a project start with `/-/`.
const PAGE_PART: &str = "/-/";
const SSH_SCHEME: &str = "ssh";
const GIT_SUFFIX: &str = ".git";

/// A GitLab project as subscribed: its id, its path (`group/subgroup/project`) and the local
/// folder its agent tabs open in (none: the selected tab's), read leniently.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: u64,
    pub path: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::settings::lenient"
    )]
    pub folder: Option<String>,
}

impl Project {
    /// Project `id` at `path`, with no folder set.
    pub fn new(id: u64, path: impl Into<String>) -> Self {
        Self {
            id,
            path: path.into(),
            folder: None,
        }
    }
}

/// What the picker asks GitLab for the text typed in its filter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProjectQuery {
    /// The user's projects matching the text, trimmed (all of them when empty).
    Search(String),
    /// One project by its path: a pasted project path or URL of this instance.
    Lookup(String),
    /// A URL of another server: the token is this instance's.
    OtherInstance,
}

/// What `input` asks for on `instance_url` (normalized): a text with a `/` and no space is a
/// project path, or a project URL (https or ssh) to look up when it is this instance's.
pub fn project_query(input: &str, instance_url: &str) -> ProjectQuery {
    let text = input.trim();
    if text.contains(char::is_whitespace) || !text.contains('/') {
        return ProjectQuery::Search(text.to_owned());
    }
    let instance = instance_url
        .split_once(SCHEME_SEPARATOR)
        .map_or(instance_url, |(_, rest)| rest);
    let Some(rest) = without_server(text, instance) else {
        return ProjectQuery::OtherInstance;
    };
    match project_path(rest) {
        Some(path) => ProjectQuery::Lookup(path),
        None => ProjectQuery::Search(text.to_owned()),
    }
}

/// `text` after its server part when that is `instance` (`host[:port][/path]`), `text` itself
/// when it has none, `None` for another server.
fn without_server<'a>(text: &'a str, instance: &str) -> Option<&'a str> {
    if let Some((scheme, rest)) = text.split_once(SCHEME_SEPARATOR) {
        let rest = without_userinfo(rest);
        if scheme.eq_ignore_ascii_case(SSH_SCHEME) {
            let (authority, path) = rest.split_once('/')?;
            return same_host(authority, instance).then_some(path);
        }
        return after_instance(rest, instance);
    }
    if let Some((host, path)) = ssh_parts(text) {
        return same_host(host, instance).then_some(path);
    }
    Some(after_instance(text, instance).unwrap_or(text))
}

/// `rest` (after the scheme) without a leading `user@` or `user:password@`.
fn without_userinfo(rest: &str) -> &str {
    let authority_end = rest.find('/').unwrap_or(rest.len());
    rest[..authority_end]
        .rfind('@')
        .map_or(rest, |at| &rest[at + 1..])
}

/// Whether `host` (a host, with a port or not) is the host of `instance` (`host[:port][/path]`).
fn same_host(host: &str, instance: &str) -> bool {
    let host_only = |text: &str| {
        let authority = text.split('/').next().unwrap_or(text);
        authority.split(':').next().unwrap_or(authority).to_owned()
    };
    host_only(host).eq_ignore_ascii_case(&host_only(instance))
}

/// The host and path of an ssh remote (`git@host:group/project.git`).
fn ssh_parts(text: &str) -> Option<(&str, &str)> {
    let (user_host, path) = text.split_once(':')?;
    let (_, host) = user_host.rsplit_once('@')?;
    Some((host, path))
}

/// What follows `instance` and a `/` at the start of `rest`, ignoring ASCII case.
fn after_instance<'a>(rest: &'a str, instance: &str) -> Option<&'a str> {
    let head = rest.get(..instance.len())?;
    let tail = rest[instance.len()..].strip_prefix('/')?;
    head.eq_ignore_ascii_case(instance).then_some(tail)
}

/// The project path a URL's path starts with: up to its `/-/` page part, query or fragment,
/// without `.git`; `None` without a namespace (a group or user page).
fn project_path(rest: &str) -> Option<String> {
    let end = rest.find(['?', '#']).unwrap_or(rest.len());
    let path = &rest[..end];
    let path = path.find(PAGE_PART).map_or(path, |at| &path[..at]);
    let path = path.trim_matches('/');
    let path = path.strip_suffix(GIT_SUFFIX).unwrap_or(path);
    path.contains('/').then(|| path.to_owned())
}

/// The project path the git remote `remote` names on `instance_url` (normalized): ssh
/// (`git@host:group/project.git`, `ssh://git@host:port/group/project`) or http(s), with
/// `.git` or not, the host compared ignoring case; `None` for another server's remote or one
/// without a server (a local path).
pub fn remote_project(remote: &str, instance_url: &str) -> Option<String> {
    let text = remote.trim();
    if !text.contains(SCHEME_SEPARATOR) && ssh_parts(text).is_none() {
        return None;
    }
    let instance = instance_url
        .split_once(SCHEME_SEPARATOR)
        .map_or(instance_url, |(_, rest)| rest);
    project_path(without_server(text, instance)?)
}

/// Whether `remote` is project `path` on `instance_url`, ignoring case as GitLab does.
pub fn is_project_remote(remote: &str, instance_url: &str, path: &str) -> bool {
    remote_project(remote, instance_url).is_some_and(|named| named.eq_ignore_ascii_case(path))
}

/// `remote` as shown to the user: without a `user:password@` part, which may hold a token.
pub fn shown_remote(remote: &str) -> String {
    let text = remote.trim();
    match text.split_once(SCHEME_SEPARATOR) {
        Some((scheme, rest)) => format!("{scheme}{SCHEME_SEPARATOR}{}", without_userinfo(rest)),
        None => text.to_owned(),
    }
}

/// The request listing the user's projects matching `text` (all of them when empty).
pub fn search_path(text: &str) -> String {
    let mut path = format!("{PROJECTS_PATH}?{SEARCH_PARAMETERS}&per_page={PAGE_SIZE}");
    if !text.is_empty() {
        path.push_str("&search=");
        path.push_str(&encode(text));
    }
    path
}

/// The request reading the project at `project_path`.
pub fn lookup_path(project_path: &str) -> String {
    format!("{PROJECTS_PATH}/{}", encode(project_path))
}

/// `text` percent-encoded for a URL path segment or query value (`/` included).
pub fn encode(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[derive(Deserialize)]
struct ProjectJson {
    id: u64,
    path_with_namespace: String,
}

impl From<ProjectJson> for Project {
    fn from(json: ProjectJson) -> Self {
        Self::new(json.id, json.path_with_namespace)
    }
}

/// The projects a search found, or why there are none, as the picker says it; `url` is the
/// instance asked (normalized).
pub fn search_answer(outcome: HttpOutcome, url: &str) -> Result<Vec<Project>, String> {
    match outcome {
        HttpOutcome::Answer {
            status: 200, body, ..
        } => serde_json::from_str::<Vec<ProjectJson>>(&body)
            .map(|projects| projects.into_iter().map(Project::from).collect())
            .map_err(|_| not_gitlab(url)),
        other => Err(problem(other, url)),
    }
}

/// The project a lookup found, `None` when GitLab has none at that path (or hides it: no
/// access), or why it couldn't tell.
pub fn lookup_answer(outcome: HttpOutcome, url: &str) -> Result<Option<Project>, String> {
    match outcome {
        HttpOutcome::Answer {
            status: 200, body, ..
        } => serde_json::from_str::<ProjectJson>(&body)
            .map(|project| Some(project.into()))
            .map_err(|_| not_gitlab(url)),
        HttpOutcome::Answer { status: 404, .. } => Ok(None),
        other => Err(problem(other, url)),
    }
}

fn not_gitlab(url: &str) -> String {
    connection::result_text(&connection::TestResult::NotGitLab, url)
}

fn problem(outcome: HttpOutcome, url: &str) -> String {
    connection::result_text(&connection::problem(outcome), url)
}

/// The subscribed projects per instance URL (normalized), each list sorted by path. Read
/// leniently: an entry that isn't a project is dropped, the others kept.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Subscriptions(BTreeMap<String, Vec<Project>>);

impl<'de> Deserialize<'de> for Subscriptions {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let lists = BTreeMap::<String, Value>::deserialize(deserializer)?;
        let lists = lists
            .into_iter()
            .map(|(url, list)| (url, lenient_projects(list)))
            .filter(|(_, projects)| !projects.is_empty())
            .collect();
        Ok(Self(lists))
    }
}

/// The projects in `list` that read as projects.
fn lenient_projects(list: Value) -> Vec<Project> {
    let Value::Array(items) = list else {
        return Vec::new();
    };
    let mut projects: Vec<Project> = items
        .into_iter()
        .filter_map(|item| serde_json::from_value(item).ok())
        .collect();
    sort_by_path(&mut projects);
    projects
}

fn sort_by_path(projects: &mut [Project]) {
    projects.sort_by_key(|project| project.path.to_lowercase());
}

impl Subscriptions {
    /// The projects subscribed on `url`, sorted by path.
    pub fn projects(&self, url: &str) -> &[Project] {
        self.0.get(url).map_or(&[], Vec::as_slice)
    }

    pub fn is_subscribed(&self, url: &str, id: u64) -> bool {
        self.projects(url).iter().any(|project| project.id == id)
    }

    /// Subscribe to `project` on `url`; nothing when it is already subscribed.
    pub fn subscribe(&mut self, url: &str, project: Project) {
        if self.is_subscribed(url, project.id) {
            return;
        }
        let projects = self.0.entry(url.to_owned()).or_default();
        projects.push(project);
        sort_by_path(projects);
    }

    /// The local folder set for project `id` on `url`.
    pub fn folder(&self, url: &str, id: u64) -> Option<&str> {
        let project = self.projects(url).iter().find(|project| project.id == id)?;
        project.folder.as_deref()
    }

    /// Set project `id`'s folder on `url` to `folder`, trimmed (empty: none).
    pub fn set_folder(&mut self, url: &str, id: u64, folder: &str) {
        let Some(projects) = self.0.get_mut(url) else {
            return;
        };
        let folder = folder.trim();
        if let Some(project) = projects.iter_mut().find(|project| project.id == id) {
            project.folder = (!folder.is_empty()).then(|| folder.to_owned());
        }
    }

    /// Unsubscribe from project `id` on `url`; an instance left without any is dropped.
    pub fn remove(&mut self, url: &str, id: u64) {
        let Some(projects) = self.0.get_mut(url) else {
            return;
        };
        projects.retain(|project| project.id != id);
        if projects.is_empty() {
            self.0.remove(url);
        }
    }

    /// Whether `found` (GitLab's answer) gives a subscribed project of `url` a new path.
    pub fn has_new_paths(&self, url: &str, found: &[Project]) -> bool {
        self.projects(url)
            .iter()
            .any(|project| new_path(project, found).is_some())
    }

    /// Take the paths `found` gives subscribed projects of `url` (renamed or moved).
    pub fn refresh_paths(&mut self, url: &str, found: &[Project]) {
        let Some(projects) = self.0.get_mut(url) else {
            return;
        };
        for project in projects.iter_mut() {
            if let Some(path) = new_path(project, found) {
                project.path = path.to_owned();
            }
        }
        sort_by_path(projects);
    }
}

/// The path `found` gives `project` when it differs from the one kept.
fn new_path<'a>(project: &Project, found: &'a [Project]) -> Option<&'a str> {
    found
        .iter()
        .find(|other| other.id == project.id && other.path != project.path)
        .map(|other| other.path.as_str())
}

#[cfg(test)]
mod tests;
