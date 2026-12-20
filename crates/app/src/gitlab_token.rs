//! The GitLab token, one per instance URL, in the OS credential store (Windows Credential
//! Manager, the Secret Service on Linux, the macOS Keychain), never in a file. Each URL's token
//! is read once per run, off the UI thread: by the merge request poller once the page's switch
//! is on and a project is subscribed (at launch or later), or when the Merge Requests settings
//! page or the Merge Requests page first shows it (a read that failed is tried again when either
//! is shown again); saves and removals run off the UI thread one after another, in order.
//! Observers of [`GitLabTokens`] (the settings pane, the Merge Requests page) redraw on each
//! change.

use std::collections::HashMap;
use std::sync::Arc;

use futures::FutureExt;
use futures::future::Shared;
use gpui_kit::{App, AppContext, Global, Task};
use workspace_model::gitlab::TokenState;

#[cfg(not(test))]
mod system_store;
#[cfg(test)]
pub(crate) mod tests;

/// A store holding one token per instance URL. Errors are the store's own text.
pub trait CredentialStore: Send + Sync {
    /// The token stored for `url`, if any.
    fn read(&self, url: &str) -> Result<Option<String>, String>;
    fn write(&self, url: &str, token: &str) -> Result<(), String>;
    /// Removes `url`'s token; none stored is no error.
    fn remove(&self, url: &str) -> Result<(), String>;
}

/// What this run knows of each URL's token, and the queue of changes to the store.
pub struct GitLabTokens {
    store: Arc<dyn CredentialStore>,
    states: HashMap<Arc<str>, TokenState>,
    /// The last failed save or removal per URL, until a change to it succeeds.
    failures: HashMap<Arc<str>, String>,
    /// The last save or removal queued: the next one waits for it.
    last_change: Option<Shared<Task<()>>>,
    /// Saves and removals that succeeded this run: the merge request poller starts again on
    /// a change.
    changes: u64,
}

impl Global for GitLabTokens {}

impl Default for GitLabTokens {
    fn default() -> Self {
        Self::with_store(default_store())
    }
}

impl GitLabTokens {
    pub fn with_store(store: Arc<dyn CredentialStore>) -> Self {
        Self {
            store,
            states: HashMap::new(),
            failures: HashMap::new(),
            last_change: None,
            changes: 0,
        }
    }
}

#[cfg(not(test))]
fn default_store() -> Arc<dyn CredentialStore> {
    Arc::new(system_store::SystemStore::default())
}

/// Tests never touch the real credential store.
#[cfg(test)]
fn default_store() -> Arc<dyn CredentialStore> {
    Arc::new(tests::MemoryStore::default())
}

/// What this run knows of `url`'s token.
pub fn token_state(url: &str, cx: &App) -> TokenState {
    cx.try_global::<GitLabTokens>()
        .and_then(|tokens| tokens.states.get(url).cloned())
        .unwrap_or_default()
}

/// How many saves and removals succeeded this run, whatever their URL.
pub fn changes(cx: &App) -> u64 {
    cx.try_global::<GitLabTokens>()
        .map_or(0, |tokens| tokens.changes)
}

/// The error of the last save or removal of `url`'s token, while no later one succeeded.
pub fn failure(url: &str, cx: &App) -> Option<String> {
    cx.try_global::<GitLabTokens>()
        .and_then(|tokens| tokens.failures.get(url).cloned())
}

/// Read `url`'s token off the UI thread, unless it was read (or is being read) this run.
pub fn read_once(url: &str, cx: &mut App) {
    if url.is_empty() || token_state(url, cx) != TokenState::Unread {
        return;
    }
    let url: Arc<str> = url.into();
    let tokens = cx.default_global::<GitLabTokens>();
    tokens.states.insert(url.clone(), TokenState::Reading);
    let store = tokens.store.clone();
    cx.spawn(async move |cx| {
        let read = cx
            .background_spawn({
                let url = url.clone();
                async move { store.read(&url) }
            })
            .await;
        cx.update(|cx| finish_read(url, read, cx));
    })
    .detach();
}

fn finish_read(url: Arc<str>, read: Result<Option<String>, String>, cx: &mut App) {
    // A save or removal that ended first knows better.
    if token_state(&url, cx) != TokenState::Reading {
        return;
    }
    let state = match read {
        Ok(Some(_)) => TokenState::Stored,
        Ok(None) => TokenState::Missing,
        Err(error) => TokenState::Unavailable(error),
    };
    cx.default_global::<GitLabTokens>()
        .states
        .insert(url, state);
}

/// Read `url`'s token again off the UI thread once the changes queued before ended, so a test
/// right after a save sends the saved token. The state follows what was read
/// ([`note_read`]).
pub fn read_fresh(url: Arc<str>, cx: &mut App) -> Task<Result<Option<String>, String>> {
    if !cx.has_global::<GitLabTokens>() {
        cx.set_global(GitLabTokens::default());
    }
    let tokens = cx.global::<GitLabTokens>();
    let (store, previous) = (tokens.store.clone(), tokens.last_change.clone());
    cx.spawn(async move |cx| {
        if let Some(previous) = previous {
            previous.await;
        }
        let read = cx
            .background_spawn({
                let url = url.clone();
                async move { store.read(&url) }
            })
            .await;
        cx.update(|cx| note_read(url, &read, cx));
        read
    })
}

/// Take what a fresh read found as `url`'s state (a token changed by another instance), if it
/// differs.
fn note_read(url: Arc<str>, read: &Result<Option<String>, String>, cx: &mut App) {
    let state = match read {
        Ok(Some(_)) => TokenState::Stored,
        Ok(None) => TokenState::Missing,
        Err(error) => TokenState::Unavailable(error.clone()),
    };
    if token_state(&url, cx) != state {
        cx.default_global::<GitLabTokens>()
            .states
            .insert(url, state);
    }
}

/// Forget the read errors, so the token control reads those URLs again on its next draw: the
/// Merge Requests page calls it each time it is shown, giving one new read per page show.
pub fn retry_unavailable(cx: &mut App) {
    let unavailable = |state: &TokenState| matches!(state, TokenState::Unavailable(_));
    let any = cx
        .try_global::<GitLabTokens>()
        .is_some_and(|tokens| tokens.states.values().any(unavailable));
    if !any {
        return;
    }
    let tokens = cx.default_global::<GitLabTokens>();
    for state in tokens
        .states
        .values_mut()
        .filter(|state| unavailable(state))
    {
        *state = TokenState::Unread;
    }
}

/// Store `token` for `url` off the UI thread, after the changes queued before.
pub fn save(url: &str, token: String, cx: &mut App) {
    queue_change(
        url,
        move |store, url| store.write(url, &token),
        TokenState::Stored,
        cx,
    );
}

/// Remove `url`'s token off the UI thread, after the changes queued before.
pub fn remove(url: &str, cx: &mut App) {
    queue_change(url, |store, url| store.remove(url), TokenState::Missing, cx);
}

/// Run `change` on the store once the last queued change ended; `url` is then in state `done`
/// or keeps its failure. Changes are never cancelled: the queue lives in the global.
fn queue_change(
    url: &str,
    change: impl FnOnce(&dyn CredentialStore, &str) -> Result<(), String> + Send + 'static,
    done: TokenState,
    cx: &mut App,
) {
    let url: Arc<str> = url.into();
    let tokens = cx.default_global::<GitLabTokens>();
    let (store, previous) = (tokens.store.clone(), tokens.last_change.take());
    let task = cx.spawn(async move |cx| {
        if let Some(previous) = previous {
            previous.await;
        }
        let result = cx
            .background_spawn({
                let url = url.clone();
                async move { change(store.as_ref(), &url) }
            })
            .await;
        cx.update(|cx| finish_change(url, result, done, cx));
    });
    cx.default_global::<GitLabTokens>().last_change = Some(task.shared());
}

fn finish_change(url: Arc<str>, result: Result<(), String>, done: TokenState, cx: &mut App) {
    let tokens = cx.default_global::<GitLabTokens>();
    match result {
        Ok(()) => {
            tokens.changes += 1;
            tokens.failures.remove(&url);
            tokens.states.insert(url, done);
        }
        Err(error) => {
            tokens.failures.insert(url, error);
        }
    }
}
