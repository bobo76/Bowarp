//! The GitLab connection's pure parts: the instance URL as saved, and what the Merge Requests
//! settings page says about the token kept for it in the OS credential store. Test connection
//! is in `connection`, project subscriptions in `projects`.

pub mod agent_prompt;
pub mod alert_notice;
pub mod approvals;
pub mod closed_worktrees;
pub mod connection;
pub mod ignored_users;
mod last_review;
pub mod merge_requests;
pub mod merge_status;
pub mod page;
pub mod pipelines;
pub mod project_folder;
pub mod projects;
pub mod proxy;
pub mod reminder_hold;
pub mod reminders;
pub mod resolved_threads;
pub mod review_state;
pub mod reviewers;
pub mod seen;

const DEFAULT_SCHEME: &str = "https";
const SCHEME_SEPARATOR: &str = "://";
/// Path parts that start a GitLab page or API address, not the instance's own.
const NON_INSTANCE_PATHS: [&str; 2] = ["/-/", "/api/v4"];

/// The instance URL as saved: spaces trimmed, `https://` added when there is no scheme, the
/// scheme and host lowercased, and anything from `/-/` or `/api/v4` on and trailing slashes
/// dropped. Other paths stay (GitLab under a subpath). Empty stays empty: not set.
pub fn normalize_instance_url(input: &str) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let (scheme, rest) = trimmed
        .split_once(SCHEME_SEPARATOR)
        .unwrap_or((DEFAULT_SCHEME, trimmed));
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let path = &path[..instance_path_end(path)];
    format!(
        "{}{SCHEME_SEPARATOR}{}{}",
        scheme.to_lowercase(),
        host.to_lowercase(),
        path.trim_end_matches('/')
    )
}

/// Where the instance's own path ends in `path`: at the first page or API part.
fn instance_path_end(path: &str) -> usize {
    NON_INSTANCE_PATHS
        .iter()
        .filter_map(|part| {
            path.find(part)
                .filter(|&at| ends_segment(path, at + part.len()))
        })
        .min()
        .unwrap_or(path.len())
}

/// Whether `at` in `path` is at its end, after a `/` or before one.
fn ends_segment(path: &str, at: usize) -> bool {
    at == path.len() || path[..at].ends_with('/') || path[at..].starts_with('/')
}

/// What the app knows of the token stored for one instance URL, this run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum TokenState {
    /// Not read yet.
    #[default]
    Unread,
    /// Being read off the UI thread.
    Reading,
    Missing,
    Stored,
    /// The credential store can't be used, with its error.
    Unavailable(String),
}

impl TokenState {
    /// Whether the token field takes a token: a URL is set and the store can be used.
    pub fn accepts_token(&self, url: &str) -> bool {
        !url.is_empty() && !matches!(self, Self::Unavailable(_))
    }

    /// The token field's placeholder: never the token, only whether one is stored.
    pub fn placeholder(&self) -> &'static str {
        match self {
            Self::Stored => "Token stored: paste a new one to replace it",
            _ => "Paste a personal access token",
        }
    }
}

/// The token row's description for `url` (normalized) in `state`, with the last failed
/// save or removal's error.
pub fn token_description(url: &str, state: &TokenState, failure: Option<&str>) -> String {
    if url.is_empty() {
        return "Set the GitLab URL first: the token is kept for that URL.".to_owned();
    }
    if let TokenState::Unavailable(error) = state {
        return format!(
            "The system credential store is unavailable ({error}). The token is never written \
             to a file."
        );
    }
    let mut text = format!(
        "A personal access token with the read_api scope, kept in the system credential store \
         for this URL, never in the settings file. {}",
        token_status(state)
    );
    if let Some(error) = failure {
        text.push_str(&format!(" Last change failed: {error}"));
    }
    text
}

fn token_status(state: &TokenState) -> &'static str {
    match state {
        TokenState::Stored => "A token is stored.",
        TokenState::Missing => "No token stored.",
        _ => "Reading the credential store…",
    }
}

#[cfg(test)]
mod tests;
