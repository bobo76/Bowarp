use super::*;

const URL: &str = "https://gitlab.example.com";
const USER: &str = r#"{"id":1,"name":"Ada Lovelace","username":"ada","state":"active"}"#;

fn answer(status: u16, body: &str) -> HttpOutcome {
    HttpOutcome::Answer {
        status,
        body: body.to_owned(),
        headers: Headers::default(),
    }
}

fn ada() -> Account {
    Account {
        name: "Ada Lovelace".to_owned(),
        username: "ada".to_owned(),
        expires: None,
    }
}

#[test]
fn a_user_answer_names_the_account() {
    assert_eq!(user_answer(answer(200, USER)), Ok(ada()));
}

#[test]
fn statuses_map_to_their_results() {
    assert_eq!(user_answer(answer(401, "{}")), Err(TestResult::Rejected));
    assert_eq!(
        user_answer(answer(403, "{}")),
        Err(TestResult::MissingScope)
    );
    assert_eq!(user_answer(answer(404, "")), Err(TestResult::NotGitLab));
    assert_eq!(
        user_answer(answer(502, "")),
        Err(TestResult::ServerError(502))
    );
}

#[test]
fn an_answer_that_is_not_gitlabs_json_is_not_gitlab() {
    assert_eq!(
        user_answer(answer(200, "<html>")),
        Err(TestResult::NotGitLab)
    );
    assert_eq!(
        user_answer(answer(200, r#"{"id":1}"#)),
        Err(TestResult::NotGitLab)
    );
}

#[test]
fn a_redirect_names_where_it_goes() {
    let outcome = HttpOutcome::Answer {
        status: 301,
        body: String::new(),
        headers: Headers {
            location: Some("https://gitlab.example.com/api/v4/user".to_owned()),
            ..Headers::default()
        },
    };
    assert_eq!(
        user_answer(outcome),
        Err(TestResult::Redirected(
            "https://gitlab.example.com/api/v4/user".to_owned()
        ))
    );
}

#[test]
fn a_redirect_without_a_location_is_a_server_error() {
    let outcome = HttpOutcome::Answer {
        status: 302,
        body: String::new(),
        headers: Headers::default(),
    };
    assert_eq!(user_answer(outcome), Err(TestResult::ServerError(302)));
}

#[test]
fn transport_failures_map_to_unreachable_or_no_answer() {
    assert_eq!(
        user_answer(HttpOutcome::TimedOut),
        Err(TestResult::NoAnswer)
    );
    assert_eq!(
        user_answer(HttpOutcome::Failed("host not found".to_owned())),
        Err(TestResult::Unreachable("host not found".to_owned()))
    );
}

#[test]
fn the_token_answer_adds_its_expiry() {
    let body = r#"{"name":"bowarp","scopes":["read_api"],"expires_at":"2027-01-31"}"#;
    let expected = Account {
        expires: Some("2027-01-31".to_owned()),
        ..ada()
    };
    assert_eq!(
        with_token_answer(ada(), answer(200, body)),
        TestResult::Connected(expected)
    );
}

#[test]
fn a_token_without_expiry_or_with_the_api_scope_connects() {
    let body = r#"{"scopes":["api"],"expires_at":null}"#;
    assert_eq!(
        with_token_answer(ada(), answer(200, body)),
        TestResult::Connected(ada())
    );
}

#[test]
fn a_token_without_a_reading_scope_lacks_read_api() {
    let body = r#"{"scopes":["read_user"],"expires_at":null}"#;
    assert_eq!(
        with_token_answer(ada(), answer(200, body)),
        TestResult::MissingScope
    );
}

#[test]
fn an_old_server_without_the_token_endpoint_still_connects() {
    assert_eq!(
        with_token_answer(ada(), answer(404, "")),
        TestResult::Connected(ada())
    );
    assert_eq!(
        with_token_answer(ada(), HttpOutcome::TimedOut),
        TestResult::Connected(ada())
    );
}

#[test]
fn lines_read_as_the_ux_decisions_say() {
    let text = |result: TestResult| result_line(&result, URL).text;
    assert_eq!(text(TestResult::NotTested), "Not tested");
    assert_eq!(text(TestResult::Testing), "Testing…");
    assert_eq!(text(TestResult::NoUrl), "Set the GitLab URL first");
    assert_eq!(text(TestResult::NoToken), "No token stored");
    assert_eq!(
        text(TestResult::NoAnswer),
        "No answer from gitlab.example.com"
    );
    assert_eq!(
        text(TestResult::Rejected),
        "Token rejected: wrong, expired or revoked"
    );
    assert_eq!(
        text(TestResult::MissingScope),
        "Token lacks the read_api scope"
    );
    assert_eq!(
        text(TestResult::NotGitLab),
        "Not a GitLab server at https://gitlab.example.com: use the server's address, not a \
         project's"
    );
}

#[test]
fn connected_names_the_account_and_the_expiry() {
    let expiring = Account {
        expires: Some("2027-01-31".to_owned()),
        ..ada()
    };
    let line = result_line(&TestResult::Connected(expiring), URL);
    assert_eq!(line.tone, Tone::Fine);
    assert_eq!(
        line.text,
        "Connected as Ada Lovelace (@ada), token expires 2027-01-31"
    );
    assert_eq!(line.details, None);
}

#[test]
fn a_problem_keeps_its_whole_text_for_the_tooltip() {
    let line = result_line(
        &TestResult::Unreachable("rustls: UnknownIssuer".to_owned()),
        URL,
    );
    assert_eq!(line.tone, Tone::Problem);
    assert_eq!(line.text, "Unreachable: rustls: UnknownIssuer");
    assert_eq!(line.details.as_deref(), Some(line.text.as_str()));
}

#[test]
fn over_http_an_answer_warns_the_token_is_unencrypted() {
    let url = "http://gitlab.local:8080/gitlab";
    let line = result_line(&TestResult::Connected(ada()), url);
    assert_eq!(line.tone, Tone::Problem);
    assert!(line.text.ends_with("the token travels unencrypted"));
    assert_eq!(
        result_line(&TestResult::NoAnswer, url).text,
        "No answer from gitlab.local:8080"
    );
    assert_eq!(
        result_line(
            &TestResult::Unreachable("connection refused".to_owned()),
            url
        )
        .text,
        "Unreachable: connection refused"
    );
    assert!(
        result_line(&TestResult::ServerError(502), url)
            .text
            .ends_with("the token travels unencrypted")
    );
    assert_eq!(
        result_line(&TestResult::NoToken, url).text,
        "No token stored"
    );
}
