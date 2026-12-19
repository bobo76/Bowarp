use super::*;
use crate::gitlab::connection::Headers;

const URL: &str = "https://gitlab.example.com";
const ADA: u64 = 1;
const BOB: u64 = 2;

fn project(id: u64, path: &str) -> Project {
    Project {
        id,
        path: path.to_owned(),
    }
}

fn answer(status: u16, body: &str, headers: Headers) -> HttpOutcome {
    HttpOutcome::Answer {
        status,
        body: body.to_owned(),
        headers,
    }
}

fn request(project_id: u64, iid: u64, author_id: u64, draft: bool, updated: i64) -> MergeRequest {
    MergeRequest {
        project_id,
        project_path: format!("group/p{project_id}"),
        iid,
        title: format!("MR {iid}"),
        web_url: format!("{URL}/group/p{project_id}/-/merge_requests/{iid}"),
        author_id,
        author: "Someone".to_owned(),
        draft,
        created: updated,
        updated_at: updated.to_string(),
        updated,
    }
}

fn polled(projects: Vec<(Project, Result<Vec<MergeRequest>, Failure>)>) -> PollOutcome {
    Ok(Polled {
        user_id: ADA,
        projects,
    })
}

const PAGE: &str = r#"[{"id":900,"iid":7,"project_id":3,"title":"Fix the login","state":"opened",
  "web_url":"https://gitlab.example.com/group/app/-/merge_requests/7",
  "author":{"id":2,"username":"bob","name":"Bob"},"draft":false,"work_in_progress":true,
  "created_at":"2026-12-01T10:00:00.000Z","updated_at":"2026-12-02T10:00:00.500+01:00"}]"#;

#[test]
fn a_page_reads_each_merge_request_with_its_project_and_times() {
    let headers = Headers {
        next_page: Some("2".to_owned()),
        ..Headers::default()
    };
    let page = list_answer(answer(200, PAGE, headers), &project(3, "group/app"), URL).unwrap();
    assert_eq!(page.next_page, Some(2));
    let request = &page.merge_requests[0];
    assert_eq!((request.project_id, request.iid), (3, 7));
    assert_eq!(request.project_path, "group/app");
    assert_eq!((request.author_id, request.author.as_str()), (BOB, "Bob"));
    assert!(
        request.draft,
        "work_in_progress marks a Draft on old servers"
    );
    assert_eq!(request.created, 1_796_119_200);
    assert_eq!(request.updated, 1_796_202_000);
    assert_eq!(request.updated_at, "2026-12-02T10:00:00.500+01:00");
}

#[test]
fn the_last_page_has_an_empty_next_page() {
    let headers = Headers {
        next_page: Some(String::new()),
        ..Headers::default()
    };
    let page = list_answer(answer(200, "[]", headers), &project(3, "a/b"), URL).unwrap();
    assert_eq!(
        page,
        ListPage {
            merge_requests: Vec::new(),
            next_page: None
        }
    );
    assert_eq!(wants_page(Some(2), 1), Some(2));
    assert_eq!(wants_page(Some(21), MAX_PAGES), None);
}

#[test]
fn list_path_asks_for_open_merge_requests_page_by_page() {
    assert_eq!(
        list_path(42, 3),
        "/api/v4/projects/42/merge_requests?state=opened&per_page=100&page=3"
    );
}

#[test]
fn a_missing_project_fails_alone_but_a_rejected_token_stops() {
    let p = project(3, "a/b");
    let missing = list_answer(answer(404, "", Headers::default()), &p, URL);
    assert_eq!(
        missing,
        Err(Failure::Failed("not found, or no access".to_owned()))
    );
    let rejected = list_answer(answer(401, "", Headers::default()), &p, URL);
    assert!(matches!(rejected, Err(Failure::Rejected(_))));
    let garbled = list_answer(answer(200, "<html>", Headers::default()), &p, URL);
    assert!(matches!(garbled, Err(Failure::Failed(_))));
}

#[test]
fn only_web_links_are_opened() {
    assert!(is_web_link(
        "https://gitlab.example.com/g/a/-/merge_requests/1"
    ));
    assert!(is_web_link("HTTP://gitlab.local/g/a/-/merge_requests/1"));
    assert!(!is_web_link("file:///C:/Windows/System32/calc.exe"));
    assert!(!is_web_link(r"\\server\share\run.exe"));
    assert!(!is_web_link("C:\\tools\\run.exe"));
}

#[test]
fn a_429_waits_for_its_retry_after() {
    let headers = Headers {
        retry_after: Some("120".to_owned()),
        ..Headers::default()
    };
    let limited = list_answer(answer(429, "", headers), &project(3, "a/b"), URL);
    assert_eq!(limited, Err(Failure::RateLimited(Duration::from_secs(120))));
    assert_eq!(retry_after(None), RATE_LIMIT_WAIT);
    assert_eq!(
        retry_after(Some("Wed, 21 Oct 2026 07:28:00 GMT")),
        RATE_LIMIT_WAIT
    );
    assert_eq!(retry_after(Some("0")), Duration::from_secs(1));
    assert_eq!(
        retry_after(Some("99999999999")),
        Duration::from_secs(MAX_RETRY_AFTER),
        "never longer than the longest interval"
    );
}

#[test]
fn the_user_answer_gives_the_id_and_a_403_rejects_the_token() {
    let user = r#"{"id":1,"username":"ada","name":"Ada"}"#;
    assert_eq!(
        user_answer(answer(200, user, Headers::default()), URL),
        Ok(ADA)
    );
    let forbidden = user_answer(answer(403, "", Headers::default()), URL);
    assert!(matches!(forbidden, Err(Failure::Rejected(_))));
    let offline = user_answer(HttpOutcome::Failed("refused".to_owned()), URL);
    assert_eq!(
        offline,
        Err(Failure::Failed("Unreachable: refused".to_owned()))
    );
}

#[test]
fn sections_split_mine_from_others_and_hide_others_drafts() {
    let mut board = Board::default();
    let list = vec![
        request(3, 1, ADA, true, 50),
        request(3, 2, BOB, false, 30),
        request(3, 3, BOB, true, 10),
        request(3, 4, ADA, false, 20),
    ];
    assert!(board.apply(polled(vec![(project(3, "group/p3"), Ok(list))])));
    let sections = board.sections();
    let iids = |list: &[MergeRequest]| list.iter().map(|r| r.iid).collect::<Vec<_>>();
    assert_eq!(
        iids(&sections.mine),
        vec![4, 1],
        "longest waiting first, Drafts kept"
    );
    assert_eq!(iids(&sections.to_review), vec![2]);
    assert_eq!(sections.hidden_drafts, 1);
    assert_eq!(sections.position((3, 2)), Some(2));
    assert_eq!(sections.get(1).map(|r| r.iid), Some(1));
}

#[test]
fn nothing_is_listed_before_a_good_poll() {
    let mut board = Board::default();
    assert!(!board.listed());
    assert!(!board.apply(Err(Failure::Failed("offline".to_owned()))));
    assert!(!board.listed());
    assert!(board.sections().is_empty());
}

#[test]
fn a_failed_poll_keeps_the_lists_under_a_banner() {
    let mut board = Board::default();
    board.apply(polled(vec![(
        project(3, "group/p3"),
        Ok(vec![request(3, 1, BOB, false, 1)]),
    )]));
    board.apply(Err(Failure::Failed("Unreachable: refused".to_owned())));
    assert_eq!(board.sections().to_review.len(), 1);
    assert_eq!(
        board.banner(Some("09:41")),
        vec!["Couldn't refresh: Unreachable: refused. Last updated 09:41.".to_owned()]
    );
    assert_eq!(
        board.next_delay(Duration::from_secs(300)),
        Some(Duration::from_secs(300))
    );
}

#[test]
fn a_failing_project_is_named_while_the_others_list() {
    let mut board = Board::default();
    let first = vec![
        (
            project(3, "group/p3"),
            Ok(vec![request(3, 1, BOB, false, 1)]),
        ),
        (
            project(4, "group/p4"),
            Ok(vec![request(4, 1, BOB, false, 2)]),
        ),
    ];
    board.apply(polled(first));
    let second = vec![
        (
            project(3, "group/p3"),
            Err(Failure::Failed("not found, or no access".to_owned())),
        ),
        (project(4, "group/p4"), Ok(Vec::new())),
    ];
    assert!(board.apply(polled(second)));
    assert_eq!(board.sections().to_review.len(), 1, "p3's last list stays");
    assert_eq!(
        board.banner(None),
        vec!["Couldn't list group/p3: not found, or no access".to_owned()]
    );
    assert_eq!(board.failure(), None);
}

#[test]
fn a_rejected_token_stops_polling_and_a_429_delays_it() {
    let mut board = Board::default();
    board.apply(Err(Failure::Rejected("Token rejected".to_owned())));
    assert!(board.stopped());
    assert_eq!(board.next_delay(Duration::from_secs(300)), None);
    assert_eq!(
        board.banner(None),
        vec!["Token rejected. Checking stopped: change the token, or Retry.".to_owned()]
    );
    let wait = Duration::from_secs(90);
    board.apply(polled(vec![(
        project(3, "a/b"),
        Err(Failure::RateLimited(wait)),
    )]));
    assert!(!board.stopped());
    assert_eq!(board.next_delay(Duration::from_secs(300)), Some(wait));
}

#[test]
fn unsubscribed_projects_leave_the_lists() {
    let mut board = Board::default();
    let lists = vec![
        (
            project(3, "group/p3"),
            Ok(vec![request(3, 1, BOB, false, 1)]),
        ),
        (
            project(4, "group/p4"),
            Ok(vec![request(4, 1, BOB, false, 2)]),
        ),
    ];
    board.apply(polled(lists));
    board.retain_projects(&[4]);
    let left: Vec<u64> = board.sections().requests().map(|r| r.project_id).collect();
    assert_eq!(left, vec![4]);
}

#[test]
fn keys_move_the_selection_within_the_list() {
    assert_eq!(step(None, Move::Down, 0), None);
    assert_eq!(step(None, Move::Down, 3), Some(0));
    assert_eq!(step(None, Move::Up, 3), Some(2));
    assert_eq!(step(Some(2), Move::Down, 3), Some(2));
    assert_eq!(step(Some(0), Move::Up, 3), Some(0));
    assert_eq!(step(Some(1), Move::End, 3), Some(2));
    assert_eq!(step(Some(2), Move::Home, 3), Some(0));
    assert_eq!(step(Some(2), Move::PageDown, 30), Some(12));
    assert_eq!(step(Some(25), Move::PageDown, 30), Some(29));
    assert_eq!(step(Some(5), Move::PageUp, 30), Some(0));
}

#[test]
fn a_row_shows_the_age_of_its_last_update_with_both_dates_in_its_tooltip() {
    let mut mr = request(1, 1, ADA, false, 0);
    mr.created = seconds("2026-12-01T10:00:00Z");
    mr.updated = seconds("2026-12-08T09:30:45Z");
    let now = seconds("2026-12-10T10:00:00Z");
    assert_eq!(updated_age(&mr, now), "updated 2 d");
    assert_eq!(
        dates_tooltip(&mr),
        "Created 2026-12-01 10:00 UTC · Updated 2026-12-08 09:30 UTC"
    );
    mr.updated = 0;
    assert!(dates_tooltip(&mr).ends_with("Updated unknown"));
}

#[test]
fn ages_are_coarse() {
    assert_eq!(age(1000, 1000), "1 min");
    assert_eq!(age(0, 59 * 60), "59 min");
    assert_eq!(age(0, 3 * 3600 + 5), "3 h");
    assert_eq!(age(0, 2 * 86_400 + 3600), "2 d");
    assert_eq!(age(100, 0), "1 min", "a clock behind GitLab's");
}

#[test]
fn the_check_interval_is_clamped_and_defaults_to_five_minutes() {
    assert_eq!(CheckInterval::default().minutes(), 5);
    assert_eq!(CheckInterval::new(0.0).minutes(), 1);
    assert_eq!(CheckInterval::new(90.0).minutes(), 60);
    assert_eq!(CheckInterval::new(2.6).minutes(), 3);
    assert_eq!(CheckInterval::new(f64::NAN).minutes(), 5);
    assert_eq!(CheckInterval::new(2.0).duration(), Duration::from_secs(120));
    let read: CheckInterval = serde_json::from_str("15").unwrap();
    assert_eq!(read.minutes(), 15);
}
