//! Test connection: asks the GitLab instance who the stored token belongs to
//! (`/api/v4/user`, then the token's expiry and scopes), off the UI thread. Results last for
//! the run, keyed by instance URL, so a test still going when the Merge Requests page closes
//! finishes and is shown when it opens again. Observers of [`GitLabTests`] (the settings
//! pane) redraw on each change. Every other GitLab request goes through [`fetch`], the same
//! client, behind the [`GitLabFetch`] seam.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{App, AppContext, AsyncApp, Global, Task};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use workspace_model::gitlab::connection::{
    self, Headers, HttpOutcome, TOKEN_HEADER, TOKEN_PATH, TestResult, USER_PATH,
};
use workspace_model::gitlab::proxy;

use crate::gitlab_token;

#[cfg(test)]
mod tests;

/// The stored token read again: [`gitlab_token::read_fresh`].
type TokenRead = Task<Result<Option<String>, String>>;

/// Asks an instance URL (blocking) who a token belongs to.
pub type Request = Arc<dyn Fn(&str, &str) -> TestResult + Send + Sync>;

/// GETs a path (with its query) of an instance URL with a token, blocking.
pub type Fetch = Arc<dyn Fn(&str, &str, &str) -> HttpOutcome + Send + Sync>;

/// The [`Fetch`] GitLab requests other than Test go through: [`fetch`], or in tests one
/// that never reaches the network unless a test passes one asking a local server.
pub struct GitLabFetch(pub Fetch);

impl Global for GitLabFetch {}

impl Default for GitLabFetch {
    fn default() -> Self {
        Self(default_fetch())
    }
}

#[cfg(not(test))]
fn default_fetch() -> Fetch {
    Arc::new(fetch)
}

#[cfg(test)]
fn default_fetch() -> Fetch {
    Arc::new(|_, _, _| HttpOutcome::Failed("no network in tests".to_owned()))
}

/// The [`Fetch`] requests go through, set up on first use.
pub fn fetcher(cx: &mut App) -> Fetch {
    if !cx.has_global::<GitLabFetch>() {
        cx.set_global(GitLabFetch::default());
    }
    cx.global::<GitLabFetch>().0.clone()
}

/// GET `path` (with its query) of `url` with `token`, blocking: the client Test uses (OS
/// TLS verifier, proxy, no redirect followed, [`connection::TIMEOUT`]).
pub fn fetch(url: &str, path: &str, token: &str) -> HttpOutcome {
    get(&agent(url, connection::TIMEOUT), url, path, token)
}

/// The last test of each instance URL this run, and the tests going on.
pub struct GitLabTests {
    request: Request,
    results: HashMap<Arc<str>, TestResult>,
    /// A newer test of a URL replaces (cancels) the one going on.
    running: HashMap<Arc<str>, Task<()>>,
}

impl Global for GitLabTests {}

impl Default for GitLabTests {
    fn default() -> Self {
        Self::with_request(default_request())
    }
}

impl GitLabTests {
    pub fn with_request(request: Request) -> Self {
        Self {
            request,
            results: HashMap::new(),
            running: HashMap::new(),
        }
    }
}

#[cfg(not(test))]
fn default_request() -> Request {
    Arc::new(|url, token| request(url, token, connection::TIMEOUT))
}

/// Tests never reach the network unless they pass a request to a local server.
#[cfg(test)]
fn default_request() -> Request {
    Arc::new(|_, _| TestResult::Unreachable("no network in tests".to_owned()))
}

/// The last test of `url` this run.
pub fn result(url: &str, cx: &App) -> TestResult {
    cx.try_global::<GitLabTests>()
        .and_then(|tests| tests.results.get(url).cloned())
        .unwrap_or_default()
}

/// Test `url` with the token stored for it, read again once queued token changes ended.
pub fn test(url: &str, cx: &mut App) {
    if url.is_empty() {
        set_result(url.into(), TestResult::NoUrl, cx);
        return;
    }
    let url: Arc<str> = url.into();
    let request = tests(cx).request.clone();
    let read = gitlab_token::read_fresh(url.clone(), cx);
    let task = cx.spawn({
        let url = url.clone();
        async move |cx| {
            let result = outcome(read, url.clone(), request, cx).await;
            cx.update(|cx| finish(url, result, cx));
        }
    });
    let tests = cx.global_mut::<GitLabTests>();
    tests.results.insert(url.clone(), TestResult::Testing);
    tests.running.insert(url, task);
}

/// The test's result once the token was read: no request without a token.
async fn outcome(read: TokenRead, url: Arc<str>, request: Request, cx: &AsyncApp) -> TestResult {
    match read.await {
        Err(error) => TestResult::StoreUnavailable(error),
        Ok(None) => TestResult::NoToken,
        Ok(Some(token)) => {
            cx.background_spawn(async move { request(&url, &token) })
                .await
        }
    }
}

/// Back to "Not tested": `url`'s token changed.
pub fn forget(url: &str, cx: &mut App) {
    let tested = cx
        .try_global::<GitLabTests>()
        .is_some_and(|tests| tests.results.contains_key(url) || tests.running.contains_key(url));
    if tested {
        let tests = cx.global_mut::<GitLabTests>();
        tests.results.remove(url);
        tests.running.remove(url);
    }
}

/// Record the result of the test that ended (it was "Testing…").
fn finish(url: Arc<str>, result: TestResult, cx: &mut App) {
    let tests = cx.global_mut::<GitLabTests>();
    tests.running.remove(&url);
    tests.results.insert(url, result);
}

/// The tests, made on first use (`App::default_global` would notify observers each call).
fn tests(cx: &mut App) -> &GitLabTests {
    if !cx.has_global::<GitLabTests>() {
        cx.set_global(GitLabTests::default());
    }
    cx.global::<GitLabTests>()
}

/// Record `result` for `url`, notifying observers only when it changed.
fn set_result(url: Arc<str>, result: TestResult, cx: &mut App) {
    if tests(cx).results.get(&url) != Some(&result) {
        cx.global_mut::<GitLabTests>().results.insert(url, result);
    }
}

/// Ask `url` (blocking) who `token` belongs to, waiting at most `timeout` for each answer.
fn request(url: &str, token: &str, timeout: Duration) -> TestResult {
    let agent = agent(url, timeout);
    match connection::user_answer(get(&agent, url, USER_PATH, token)) {
        Ok(account) => connection::with_token_answer(account, get(&agent, url, TOKEN_PATH, token)),
        Err(result) => result,
    }
}

/// An agent verifying TLS with the OS (its certificate store holds company CAs), using the
/// proxy from `HTTPS_PROXY`/`NO_PROXY`, else Windows' setting for `url`, never following a
/// redirect: the token header would go with it.
fn agent(url: &str, timeout: Duration) -> ureq::Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(Arc::new(ring_provider()))
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .proxy(ureq::Proxy::try_from_env().or_else(|| system_proxy(url)))
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .max_redirects(0)
        .build()
        .new_agent()
}

#[expect(
    deprecated,
    reason = "ring lacks post-quantum key exchange; aws-lc-rs needs cmake and nasm on Windows"
)]
fn ring_provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// The proxy Windows' Internet Settings name for `url`, with its bypass list applied.
fn system_proxy(url: &str) -> Option<ureq::Proxy> {
    let settings = system_proxy_settings()?;
    let address = proxy::system_proxy_for(
        url,
        settings.enabled,
        &settings.server,
        &settings.bypass_list,
    )?;
    let mut builder = ureq::Proxy::builder(ureq::ProxyProtocol::Http).host(&address.host);
    if let Some(port) = address.port {
        builder = builder.port(port);
    }
    builder.build().ok()
}

/// Windows' `ProxyEnable`, `ProxyServer` and `ProxyOverride`.
struct SystemProxySettings {
    enabled: bool,
    server: String,
    bypass_list: String,
}

#[cfg(windows)]
fn system_proxy_settings() -> Option<SystemProxySettings> {
    const INTERNET_SETTINGS: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
    let key = windows_registry::CURRENT_USER
        .open(INTERNET_SETTINGS)
        .ok()?;
    Some(SystemProxySettings {
        enabled: key.get_u32("ProxyEnable").is_ok_and(|enable| enable == 1),
        server: key.get_string("ProxyServer").unwrap_or_default(),
        bypass_list: key.get_string("ProxyOverride").unwrap_or_default(),
    })
}

#[cfg(not(windows))]
fn system_proxy_settings() -> Option<SystemProxySettings> {
    None
}

fn get(agent: &ureq::Agent, url: &str, path: &str, token: &str) -> HttpOutcome {
    let call = agent
        .get(format!("{url}{path}"))
        .header(TOKEN_HEADER, token)
        .call();
    call.map_or_else(failure, answer)
}

/// The status, the headers the app reads and the body of a response.
fn answer(mut response: ureq::http::Response<ureq::Body>) -> HttpOutcome {
    let status = response.status().as_u16();
    let headers = read_headers(response.headers());
    match response.body_mut().read_to_string() {
        Ok(body) => HttpOutcome::Answer {
            status,
            body,
            headers,
        },
        Err(error) => failure(error),
    }
}

fn read_headers(headers: &ureq::http::HeaderMap) -> Headers {
    let read = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    };
    Headers {
        location: read("location"),
        next_page: read("x-next-page"),
        retry_after: read("retry-after"),
    }
}

fn failure(error: ureq::Error) -> HttpOutcome {
    match &error {
        ureq::Error::Timeout(_) => HttpOutcome::TimedOut,
        ureq::Error::Io(io) if io.kind() == std::io::ErrorKind::TimedOut => HttpOutcome::TimedOut,
        _ => HttpOutcome::Failed(error.to_string()),
    }
}
