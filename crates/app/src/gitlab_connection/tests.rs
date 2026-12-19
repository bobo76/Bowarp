use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Mutex;
use std::thread;

use gpui_kit::TestAppContext;
use workspace_model::gitlab::connection::{Account, Headers};

use super::*;
use crate::gitlab_token::CredentialStore;
use crate::gitlab_token::tests::MemoryStore;

const TOKEN: &str = "glpat-secret";
const USER: &str = r#"{"name":"Ada Lovelace","username":"ada"}"#;
const TOKEN_INFO: &str = r#"{"scopes":["read_api"],"expires_at":"2027-01-31"}"#;
const URL: &str = "https://gitlab.example.com";
const SHORT: Duration = Duration::from_millis(300);

/// One canned answer: status line and headers after `HTTP/1.1`, then the body.
type Reply = (&'static str, &'static str);

/// A local HTTP server answering each path with its canned reply (404 otherwise), recording
/// the token header of each request. `None` as a reply keeps the connection without answering.
struct FakeServer {
    url: String,
    tokens: Arc<Mutex<Vec<Option<String>>>>,
}

impl FakeServer {
    fn start(replies: Vec<(&'static str, Option<Reply>)>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let tokens = Arc::new(Mutex::new(Vec::new()));
        let seen = tokens.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                serve(stream, &replies, &seen);
            }
        });
        Self { url, tokens }
    }

    fn tokens(&self) -> Vec<Option<String>> {
        self.tokens.lock().unwrap().clone()
    }
}

fn serve(
    mut stream: TcpStream,
    replies: &[(&'static str, Option<Reply>)],
    seen: &Mutex<Vec<Option<String>>>,
) {
    let (path, token) = read_request(&stream);
    seen.lock().unwrap().push(token);
    let reply = replies.iter().find(|(known, _)| *known == path);
    let (head, body) = match reply {
        Some((_, Some(reply))) => *reply,
        Some((_, None)) => {
            thread::sleep(SHORT * 4);
            return;
        }
        None => ("404 Not Found", ""),
    };
    let answer = format!(
        "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(answer.as_bytes()).ok();
}

/// The request's path and its token header.
fn read_request(stream: &TcpStream) -> (String, Option<String>) {
    let mut lines = BufReader::new(stream).lines().map_while(Result::ok);
    let request = lines.next().unwrap_or_default();
    let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
    let token = lines.take_while(|line| !line.is_empty()).find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case(TOKEN_HEADER)
            .then(|| value.trim().to_owned())
    });
    (path, token)
}

fn connected_server() -> FakeServer {
    FakeServer::start(vec![
        (USER_PATH, Some(("200 OK", USER))),
        (TOKEN_PATH, Some(("200 OK", TOKEN_INFO))),
    ])
}

fn ada(expires: Option<&str>) -> TestResult {
    TestResult::Connected(Account {
        name: "Ada Lovelace".to_owned(),
        username: "ada".to_owned(),
        expires: expires.map(str::to_owned),
    })
}

#[test]
fn a_test_sends_the_token_and_reads_the_account_and_its_expiry() {
    let server = connected_server();
    assert_eq!(request(&server.url, TOKEN, SHORT), ada(Some("2027-01-31")));
    assert_eq!(server.tokens(), vec![Some(TOKEN.to_owned()); 2]);
}

#[test]
fn an_old_server_without_the_token_endpoint_connects_without_expiry() {
    let server = FakeServer::start(vec![(USER_PATH, Some(("200 OK", USER)))]);
    assert_eq!(request(&server.url, TOKEN, SHORT), ada(None));
}

#[test]
fn a_rejected_token_stops_after_the_first_request() {
    let server = FakeServer::start(vec![(USER_PATH, Some(("401 Unauthorized", "{}")))]);
    assert_eq!(request(&server.url, TOKEN, SHORT), TestResult::Rejected);
    assert_eq!(server.tokens().len(), 1);
}

#[test]
fn a_project_url_is_not_a_gitlab_server() {
    let server = FakeServer::start(Vec::new());
    let project = format!("{}/group/project", server.url);
    assert_eq!(request(&project, TOKEN, SHORT), TestResult::NotGitLab);
}

#[test]
fn a_redirect_is_not_followed_so_the_token_stays_on_the_host() {
    let server = FakeServer::start(vec![(
        USER_PATH,
        Some((
            "302 Found\r\nLocation: https://elsewhere.example.com/api/v4/user",
            "",
        )),
    )]);
    assert_eq!(
        request(&server.url, TOKEN, SHORT),
        TestResult::Redirected("https://elsewhere.example.com/api/v4/user".to_owned())
    );
    assert_eq!(server.tokens().len(), 1);
}

#[test]
fn fetch_sends_the_path_with_its_query_and_the_token() {
    const SEARCH: &str = "/api/v4/projects?simple=true&search=my%20app";
    let server = FakeServer::start(vec![(SEARCH, Some(("200 OK", "[]")))]);
    assert_eq!(
        fetch(&server.url, SEARCH, TOKEN),
        HttpOutcome::Answer {
            status: 200,
            body: "[]".to_owned(),
            headers: Headers::default(),
        }
    );
    assert_eq!(server.tokens(), vec![Some(TOKEN.to_owned())]);
}

#[test]
fn a_server_that_never_answers_gives_no_answer() {
    let server = FakeServer::start(vec![(USER_PATH, None)]);
    assert_eq!(request(&server.url, TOKEN, SHORT), TestResult::NoAnswer);
}

#[test]
fn a_closed_port_is_unreachable() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    // Windows retries a refused connection for about 2 s before failing.
    let result = request(&url, TOKEN, connection::TIMEOUT);
    let TestResult::Unreachable(error) = result else {
        panic!("{result:?}");
    };
    assert!(!error.contains(TOKEN), "{error}");
}

fn install(cx: &mut TestAppContext) -> Arc<MemoryStore> {
    let store = Arc::new(MemoryStore::default());
    let shared: Arc<dyn CredentialStore> = store.clone();
    cx.update(|cx| {
        cx.set_global(gitlab_token::GitLabTokens::with_store(shared));
        let local: Request = Arc::new(|url, token| request(url, token, SHORT));
        cx.set_global(GitLabTests::with_request(local));
    });
    store
}

fn tested(cx: &mut TestAppContext, url: &str) -> TestResult {
    cx.update(|cx| result(url, cx))
}

#[gpui::test]
fn testing_reads_the_stored_token_and_keeps_the_result_for_the_url(cx: &mut TestAppContext) {
    let server = connected_server();
    let store = install(cx);
    store.write(&server.url, TOKEN).unwrap();
    assert_eq!(tested(cx, &server.url), TestResult::NotTested);
    cx.update(|cx| test(&server.url, cx));
    assert_eq!(tested(cx, &server.url), TestResult::Testing);
    cx.run_until_parked();
    assert_eq!(tested(cx, &server.url), ada(Some("2027-01-31")));
    assert_eq!(
        cx.update(|cx| gitlab_token::token_state(&server.url, cx)),
        workspace_model::gitlab::TokenState::Stored,
        "the fresh read updates the token state"
    );
    assert_eq!(
        tested(cx, "https://other.example.com"),
        TestResult::NotTested
    );
}

#[gpui::test]
fn a_test_right_after_a_save_sends_the_saved_token(cx: &mut TestAppContext) {
    let server = connected_server();
    install(cx);
    cx.update(|cx| {
        gitlab_token::save(&server.url, TOKEN.to_owned(), cx);
        test(&server.url, cx);
    });
    cx.run_until_parked();
    assert_eq!(tested(cx, &server.url), ada(Some("2027-01-31")));
    assert_eq!(server.tokens().first(), Some(&Some(TOKEN.to_owned())));
}

#[gpui::test]
fn without_url_or_token_nothing_is_sent(cx: &mut TestAppContext) {
    let server = connected_server();
    install(cx);
    cx.update(|cx| test("", cx));
    assert_eq!(tested(cx, ""), TestResult::NoUrl);
    cx.update(|cx| test(&server.url, cx));
    cx.run_until_parked();
    assert_eq!(tested(cx, &server.url), TestResult::NoToken);
    assert!(server.tokens().is_empty());
}

#[gpui::test]
fn a_store_that_cannot_be_read_says_so(cx: &mut TestAppContext) {
    let store = install(cx);
    store.set_broken(Some("locked"));
    cx.update(|cx| test("https://gitlab.example.com", cx));
    cx.run_until_parked();
    assert_eq!(
        tested(cx, "https://gitlab.example.com"),
        TestResult::StoreUnavailable("locked".to_owned())
    );
}

/// Answers each test with the token it was sent, to tell which test's result is shown.
fn echo_requests(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let echo: Request = Arc::new(|_, token| TestResult::Unreachable(token.to_owned()));
        cx.set_global(GitLabTests::with_request(echo));
    });
}

#[gpui::test]
fn a_test_forgotten_while_running_never_writes_its_result(cx: &mut TestAppContext) {
    let store = install(cx);
    echo_requests(cx);
    store.write(URL, TOKEN).unwrap();
    cx.update(|cx| test(URL, cx));
    assert_eq!(tested(cx, URL), TestResult::Testing);
    cx.update(|cx| forget(URL, cx));
    cx.run_until_parked();
    assert_eq!(tested(cx, URL), TestResult::NotTested);
}

#[gpui::test]
fn a_test_replaced_by_a_newer_one_shows_only_the_newer_result(cx: &mut TestAppContext) {
    install(cx);
    echo_requests(cx);
    cx.update(|cx| {
        gitlab_token::save(URL, "first-token".to_owned(), cx);
        test(URL, cx);
        gitlab_token::save(URL, "second-token".to_owned(), cx);
        test(URL, cx);
    });
    cx.run_until_parked();
    assert_eq!(
        tested(cx, URL),
        TestResult::Unreachable("second-token".to_owned())
    );
}

#[gpui::test]
fn forgetting_goes_back_to_not_tested(cx: &mut TestAppContext) {
    install(cx);
    cx.update(|cx| test("https://gitlab.example.com", cx));
    cx.update(|cx| forget("https://gitlab.example.com", cx));
    cx.run_until_parked();
    assert_eq!(
        tested(cx, "https://gitlab.example.com"),
        TestResult::NotTested
    );
}
