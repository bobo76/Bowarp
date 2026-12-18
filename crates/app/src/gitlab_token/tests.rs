use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use gpui_kit::TestAppContext;

use super::*;

const URL: &str = "https://gitlab.example.com";

/// A credential store in memory, counting its reads; `broken` makes every call fail with it.
#[derive(Default)]
pub struct MemoryStore {
    tokens: Mutex<HashMap<String, String>>,
    reads: AtomicUsize,
    broken: Mutex<Option<String>>,
}

impl MemoryStore {
    pub(crate) fn failing(error: &str) -> Self {
        let store = Self::default();
        store.set_broken(Some(error));
        store
    }

    pub(crate) fn set_broken(&self, error: Option<&str>) {
        *self.broken.lock().unwrap() = error.map(str::to_owned);
    }

    fn check(&self) -> Result<(), String> {
        self.broken.lock().unwrap().clone().map_or(Ok(()), Err)
    }

    fn token(&self, url: &str) -> Option<String> {
        self.tokens.lock().unwrap().get(url).cloned()
    }
}

impl CredentialStore for MemoryStore {
    fn read(&self, url: &str) -> Result<Option<String>, String> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        self.check()?;
        Ok(self.token(url))
    }

    fn write(&self, url: &str, token: &str) -> Result<(), String> {
        self.check()?;
        self.tokens.lock().unwrap().insert(url.into(), token.into());
        Ok(())
    }

    fn remove(&self, url: &str) -> Result<(), String> {
        self.check()?;
        self.tokens.lock().unwrap().remove(url);
        Ok(())
    }
}

fn install(cx: &mut TestAppContext, store: MemoryStore) -> Arc<MemoryStore> {
    let store = Arc::new(store);
    let shared: Arc<dyn CredentialStore> = store.clone();
    cx.update(|cx| cx.set_global(GitLabTokens::with_store(shared)));
    store
}

fn state(cx: &mut TestAppContext, url: &str) -> TokenState {
    cx.update(|cx| token_state(url, cx))
}

#[gpui::test]
fn a_token_is_read_once_per_url_and_run(cx: &mut TestAppContext) {
    let store = MemoryStore::default();
    store
        .tokens
        .lock()
        .unwrap()
        .insert(URL.into(), "glpat-1".into());
    let store = install(cx, store);
    assert_eq!(state(cx, URL), TokenState::Unread);
    cx.update(|cx| read_once(URL, cx));
    assert_eq!(state(cx, URL), TokenState::Reading);
    cx.update(|cx| read_once(URL, cx));
    cx.run_until_parked();
    cx.update(|cx| read_once(URL, cx));
    cx.run_until_parked();
    assert_eq!(state(cx, URL), TokenState::Stored);
    assert_eq!(store.reads.load(Ordering::SeqCst), 1);

    cx.update(|cx| read_once("https://other.example.com", cx));
    cx.run_until_parked();
    assert_eq!(state(cx, "https://other.example.com"), TokenState::Missing);
    assert_eq!(store.reads.load(Ordering::SeqCst), 2);
}

#[gpui::test]
fn no_url_reads_nothing(cx: &mut TestAppContext) {
    let store = install(cx, MemoryStore::default());
    cx.update(|cx| read_once("", cx));
    cx.run_until_parked();
    assert_eq!(state(cx, ""), TokenState::Unread);
    assert_eq!(store.reads.load(Ordering::SeqCst), 0);
}

#[gpui::test]
fn a_store_that_cannot_be_read_is_unavailable_with_its_error(cx: &mut TestAppContext) {
    install(cx, MemoryStore::failing("no Secret Service"));
    cx.update(|cx| read_once(URL, cx));
    cx.run_until_parked();
    assert_eq!(
        state(cx, URL),
        TokenState::Unavailable("no Secret Service".into())
    );
}

#[gpui::test]
fn a_read_that_failed_once_is_read_again_after_retrying(cx: &mut TestAppContext) {
    let store = install(cx, MemoryStore::failing("locked"));
    cx.update(|cx| read_once(URL, cx));
    cx.run_until_parked();
    cx.update(|cx| read_once(URL, cx));
    cx.run_until_parked();
    assert_eq!(state(cx, URL), TokenState::Unavailable("locked".into()));
    assert_eq!(store.reads.load(Ordering::SeqCst), 1, "no retry by itself");

    store.set_broken(None);
    cx.update(retry_unavailable);
    assert_eq!(state(cx, URL), TokenState::Unread);
    cx.update(|cx| read_once(URL, cx));
    cx.run_until_parked();
    assert_eq!(state(cx, URL), TokenState::Missing);
    assert_eq!(store.reads.load(Ordering::SeqCst), 2);
}

#[gpui::test]
fn retrying_leaves_the_states_that_were_read(cx: &mut TestAppContext) {
    let store = install(cx, MemoryStore::default());
    cx.update(|cx| read_once(URL, cx));
    cx.run_until_parked();
    cx.update(retry_unavailable);
    assert_eq!(state(cx, URL), TokenState::Missing);
    assert_eq!(store.reads.load(Ordering::SeqCst), 1);
}

#[gpui::test]
fn saves_and_removals_apply_in_the_order_made(cx: &mut TestAppContext) {
    let store = install(cx, MemoryStore::default());
    cx.update(|cx| {
        save(URL, "glpat-1".into(), cx);
        remove(URL, cx);
        save(URL, "glpat-2".into(), cx);
    });
    cx.run_until_parked();
    assert_eq!(store.token(URL).as_deref(), Some("glpat-2"));
    assert_eq!(state(cx, URL), TokenState::Stored);

    cx.update(|cx| remove(URL, cx));
    cx.run_until_parked();
    assert_eq!(store.token(URL), None);
    assert_eq!(state(cx, URL), TokenState::Missing);
}

#[gpui::test]
fn a_save_made_while_reading_wins_over_the_read(cx: &mut TestAppContext) {
    let store = install(cx, MemoryStore::default());
    cx.update(|cx| {
        read_once(URL, cx);
        save(URL, "glpat-1".into(), cx);
    });
    cx.run_until_parked();
    assert_eq!(state(cx, URL), TokenState::Stored);
    assert_eq!(store.token(URL).as_deref(), Some("glpat-1"));
}

#[gpui::test]
fn a_failed_change_is_kept_until_a_change_succeeds(cx: &mut TestAppContext) {
    let store = install(cx, MemoryStore::default());
    cx.update(|cx| save(URL, "glpat-1".into(), cx));
    cx.run_until_parked();
    store.set_broken(Some("access denied"));
    cx.update(|cx| remove(URL, cx));
    cx.run_until_parked();
    assert_eq!(state(cx, URL), TokenState::Stored);
    assert_eq!(
        cx.update(|cx| failure(URL, cx)).as_deref(),
        Some("access denied")
    );

    store.set_broken(None);
    cx.update(|cx| remove(URL, cx));
    cx.run_until_parked();
    assert_eq!(state(cx, URL), TokenState::Missing);
    assert_eq!(cx.update(|cx| failure(URL, cx)), None);
}
