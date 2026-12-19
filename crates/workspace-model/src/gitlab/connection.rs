//! Test connection: what GitLab's answers to the token mean, as the Merge Requests page's
//! Connection row shows them. The token itself never appears in any text here.

use std::time::Duration;

use serde::Deserialize;

/// How long a test waits for each answer before it reads "No answer".
pub const TIMEOUT: Duration = Duration::from_secs(15);
/// Who the token belongs to.
pub const USER_PATH: &str = "/api/v4/user";
/// The token's own expiry and scopes (GitLab 15.5 and later; older servers answer 404).
pub const TOKEN_PATH: &str = "/api/v4/personal_access_tokens/self";
/// The header GitLab reads a personal access token from.
pub const TOKEN_HEADER: &str = "PRIVATE-TOKEN";
/// Scopes that let the app read merge requests.
const READING_SCOPES: [&str; 2] = ["read_api", "api"];
const INSECURE_SCHEME: &str = "http://";

/// What one request gave: an answer, or why there was none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HttpOutcome {
    Answer {
        status: u16,
        body: String,
        headers: Headers,
    },
    /// No answer within [`TIMEOUT`].
    TimedOut,
    /// No answer: host not found, connection refused, TLS failure..., with its error.
    Failed(String),
}

/// The response headers the app reads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Headers {
    /// `Location`, on a redirect.
    pub location: Option<String>,
    /// `X-Next-Page`: the next page of a paginated list, empty or absent on the last one.
    pub next_page: Option<String>,
    /// `Retry-After`, on a 429.
    pub retry_after: Option<String>,
}

/// Who the token belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub name: String,
    pub username: String,
    /// The token's expiry date (`YYYY-MM-DD`), when it has one.
    pub expires: Option<String>,
}

/// The last test of one instance URL, this run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum TestResult {
    #[default]
    NotTested,
    Testing,
    Connected(Account),
    NoUrl,
    NoToken,
    /// The credential store couldn't be read, with its error.
    StoreUnavailable(String),
    Unreachable(String),
    NoAnswer,
    /// 401: wrong, expired or revoked.
    Rejected,
    /// 403, or a token whose scopes can't read merge requests.
    MissingScope,
    /// 404, or an answer that isn't GitLab's.
    NotGitLab,
    /// A redirect, to its `Location`.
    Redirected(String),
    /// Any other status.
    ServerError(u16),
}

/// The account the answer to [`USER_PATH`] names, or the result it means instead.
pub fn user_answer(outcome: HttpOutcome) -> Result<Account, TestResult> {
    match outcome {
        HttpOutcome::Answer {
            status: 200, body, ..
        } => parse_user(&body).ok_or(TestResult::NotGitLab),
        other => Err(problem(other)),
    }
}

/// What an outcome other than a 200 answer means, in any request to the instance.
pub fn problem(outcome: HttpOutcome) -> TestResult {
    let (status, location) = match outcome {
        HttpOutcome::Answer {
            status, headers, ..
        } => (status, headers.location),
        HttpOutcome::TimedOut => return TestResult::NoAnswer,
        HttpOutcome::Failed(error) => return TestResult::Unreachable(error),
    };
    match status {
        300..=399 => location.map_or(TestResult::ServerError(status), TestResult::Redirected),
        401 => TestResult::Rejected,
        403 => TestResult::MissingScope,
        404 => TestResult::NotGitLab,
        _ => TestResult::ServerError(status),
    }
}

#[derive(Deserialize)]
struct User {
    name: String,
    username: String,
}

fn parse_user(body: &str) -> Option<Account> {
    let user: User = serde_json::from_str(body).ok()?;
    Some(Account {
        name: user.name,
        username: user.username,
        expires: None,
    })
}

#[derive(Deserialize)]
struct TokenInfo {
    #[serde(default)]
    expires_at: Option<String>,
    #[serde(default)]
    scopes: Vec<String>,
}

/// The result once [`TOKEN_PATH`] answered too: its expiry joins the account, and a token
/// without a reading scope fails. Any other answer (404 on old servers) leaves the account as
/// it is.
pub fn with_token_answer(account: Account, outcome: HttpOutcome) -> TestResult {
    let info = match outcome {
        HttpOutcome::Answer {
            status: 200, body, ..
        } => serde_json::from_str::<TokenInfo>(&body).ok(),
        _ => None,
    };
    let Some(info) = info else {
        return TestResult::Connected(account);
    };
    let reads = info.scopes.is_empty()
        || info
            .scopes
            .iter()
            .any(|scope| READING_SCOPES.contains(&scope.as_str()));
    if !reads {
        return TestResult::MissingScope;
    }
    TestResult::Connected(Account {
        expires: info.expires_at,
        ..account
    })
}

/// How the Connection row's line looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Fine,
    Neutral,
    Busy,
    Problem,
}

/// The Connection row's result line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResultLine {
    pub tone: Tone,
    pub text: String,
    /// The whole text for a tooltip, when the line may be cut.
    pub details: Option<String>,
}

/// The line for `result`, tested against `url` (normalized). Over `http://` a server's answer
/// warns that the token travels unencrypted.
pub fn result_line(result: &TestResult, url: &str) -> ResultLine {
    let (mut tone, mut text) = (result_tone(result), result_text(result, url));
    if answered(result) && url.starts_with(INSECURE_SCHEME) {
        tone = Tone::Problem;
        text.push_str(" · over http://, the token travels unencrypted");
    }
    let details = (tone == Tone::Problem).then(|| text.clone());
    ResultLine {
        tone,
        text,
        details,
    }
}

/// Whether the server answered `result`'s request.
fn answered(result: &TestResult) -> bool {
    !matches!(
        result,
        TestResult::NotTested
            | TestResult::Testing
            | TestResult::NoUrl
            | TestResult::NoToken
            | TestResult::StoreUnavailable(_)
            | TestResult::Unreachable(_)
            | TestResult::NoAnswer
    )
}

fn result_tone(result: &TestResult) -> Tone {
    match result {
        TestResult::NotTested => Tone::Neutral,
        TestResult::Testing => Tone::Busy,
        TestResult::Connected(_) => Tone::Fine,
        _ => Tone::Problem,
    }
}

/// The Connection row's text for `result`, without the http:// warning.
pub(super) fn result_text(result: &TestResult, url: &str) -> String {
    match result {
        TestResult::NotTested => "Not tested".to_owned(),
        TestResult::Testing => "Testing…".to_owned(),
        TestResult::Connected(account) => connected_text(account),
        TestResult::NoUrl => "Set the GitLab URL first".to_owned(),
        TestResult::NoToken => "No token stored".to_owned(),
        TestResult::StoreUnavailable(error) => format!("Credential store unavailable: {error}"),
        TestResult::Unreachable(error) => format!("Unreachable: {error}"),
        TestResult::NoAnswer => format!("No answer from {}", host(url)),
        TestResult::Rejected => "Token rejected: wrong, expired or revoked".to_owned(),
        TestResult::MissingScope => "Token lacks the read_api scope".to_owned(),
        TestResult::NotGitLab => {
            format!("Not a GitLab server at {url}: use the server's address, not a project's")
        }
        TestResult::Redirected(to) => format!("{url} redirects to {to}: use that address"),
        TestResult::ServerError(status) => format!("The server answered HTTP {status}"),
    }
}

fn connected_text(account: &Account) -> String {
    let mut text = format!("Connected as {} (@{})", account.name, account.username);
    if let Some(date) = &account.expires {
        text.push_str(&format!(", token expires {date}"));
    }
    text
}

/// The host (with its port) of a normalized URL.
fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split('/').next().unwrap_or(rest)
}

#[cfg(test)]
mod tests;
