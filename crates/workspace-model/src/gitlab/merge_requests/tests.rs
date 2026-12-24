use super::*;
use crate::gitlab::connection::Headers;
use crate::gitlab::review_state::{Note, Thread};

const URL: &str = "https://gitlab.example.com";
const ADA: u64 = 1;
const BOB: u64 = 2;

fn project(id: u64, path: &str) -> Project {
    Project {
        id,
        path: path.to_owned(),
        folder: None,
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
        source_branch: String::new(),
        from_fork: false,
        author_id,
        author: "Someone".to_owned(),
        reviewers: Vec::new(),
        draft,
        created: updated,
        updated_at: updated.to_string(),
        updated,
        review: ReviewState::Unknown,
        approval: None,
        resolved_threads: None,
        reviewer_words: None,
    }
}

fn polled(projects: Vec<(Project, Result<Vec<MergeRequest>, Failure>)>) -> PollOutcome {
    Ok(Polled {
        user_id: ADA,
        projects,
        reviews: Vec::new(),
        pipelines: Vec::new(),
    })
}

const PAGE: &str = r#"[{"id":900,"iid":7,"project_id":3,"title":"Fix the login","state":"opened",
  "web_url":"https://gitlab.example.com/group/app/-/merge_requests/7","source_branch":"fix-login",
  "source_project_id":3,"author":{"id":2,"username":"bob","name":"Bob"},"draft":false,
  "work_in_progress":true,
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
    assert_eq!(request.source_branch, "fix-login");
    assert!(!request.from_fork, "its branch is in the project");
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
fn a_merge_request_without_a_source_branch_still_reads() {
    let page = PAGE.replace(r#""source_branch":"fix-login","#, "");
    let read = list_answer(
        answer(200, &page, Headers::default()),
        &project(3, "a/b"),
        URL,
    );
    assert_eq!(read.unwrap().merge_requests[0].source_branch, "");
}

#[test]
fn the_reviewers_read_and_a_list_without_them_still_reads() {
    let draft = r#""draft":false"#;
    let read = |reviewers: &str| {
        let page = PAGE.replace(draft, &format!("{reviewers}{draft}"));
        let answered = answer(200, &page, Headers::default());
        let page = list_answer(answered, &project(3, "a/b"), URL).unwrap();
        page.merge_requests.into_iter().next().unwrap()
    };
    let assigned = read(
        r#""reviewers":[{"id":3,"username":"carol","name":"Carol"},
                        {"id":1,"username":"ada","name":"Ada"}],"#,
    );
    let names: Vec<&str> = assigned.reviewers.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["Carol", "Ada"]);
    assert!(assigned.is_reviewer(ADA) && !assigned.is_reviewer(BOB));
    for none in ["", r#""reviewers":null,"#, r#""reviewers":[],"#] {
        assert!(read(none).reviewers.is_empty(), "{none}");
    }
}

#[test]
fn the_sections_name_the_reviewers_for_the_user_in_both_lists() {
    let ada = Reviewer {
        id: ADA,
        name: "Ada".to_owned(),
    };
    let reviewed = |iid, author_id| MergeRequest {
        reviewers: vec![ada.clone()],
        ..request(3, iid, author_id, false, 10)
    };
    let mut board = Board::default();
    let list = vec![
        reviewed(1, ADA),
        reviewed(2, BOB),
        request(3, 3, BOB, false, 20),
    ];
    board.apply(polled(vec![(project(3, "group/p3"), Ok(list))]));
    let sections = board.sections(ReviewOrder::ByState);
    let text = |request: &MergeRequest| {
        let words = request.reviewer_words.as_deref();
        words.map(|words| words.text.clone())
    };
    let you = Some("Reviewer: you".to_owned());
    assert_eq!(text(&sections.mine[0]), you);
    assert_eq!(text(&sections.to_review[0]), you);
    assert_eq!(text(&sections.to_review[1]), None, "nobody assigned");
}

#[test]
fn a_merge_request_from_another_project_is_from_a_fork() {
    let fork = PAGE.replace(r#""source_project_id":3"#, r#""source_project_id":44"#);
    let old_server = PAGE.replace(r#""source_project_id":3,"#, "");
    let from_fork = |page: &str| {
        let read = list_answer(
            answer(200, page, Headers::default()),
            &project(3, "a/b"),
            URL,
        );
        read.unwrap().merge_requests[0].from_fork
    };
    assert!(from_fork(&fork));
    assert!(!from_fork(&old_server), "missing: the project's own");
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
    let sections = board.sections(ReviewOrder::ByState);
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
    assert!(board.sections(ReviewOrder::ByState).is_empty());
}

#[test]
fn a_failed_poll_keeps_the_lists_under_a_banner() {
    let mut board = Board::default();
    board.apply(polled(vec![(
        project(3, "group/p3"),
        Ok(vec![request(3, 1, BOB, false, 1)]),
    )]));
    board.apply(Err(Failure::Failed("Unreachable: refused".to_owned())));
    assert_eq!(board.sections(ReviewOrder::ByState).to_review.len(), 1);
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
    assert_eq!(
        board.sections(ReviewOrder::ByState).to_review.len(),
        1,
        "p3's last list stays"
    );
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
    let left: Vec<u64> = board
        .sections(ReviewOrder::ByState)
        .requests()
        .map(|r| r.project_id)
        .collect();
    assert_eq!(left, vec![4]);
}

fn reviewed(key: (u64, u64), threads: Vec<Thread>) -> ((u64, u64), Result<Activity, Failure>) {
    let activity = Activity {
        threads,
        pushes: vec![1],
        marked_ready: None,
        approvers: Vec::new(),
    };
    (key, Ok(activity))
}

fn note(author_id: u64, created: i64) -> Thread {
    Thread {
        resolvable: true,
        notes: vec![Note {
            author_id,
            author: String::new(),
            created,
        }],
        ..Thread::default()
    }
}

#[test]
fn sections_sort_by_state_then_longest_waiting_with_unread_ones_last() {
    let mut board = Board::default();
    let list = vec![
        request(3, 1, BOB, false, 10),
        request(3, 2, BOB, false, 20),
        request(3, 3, BOB, false, 30),
        request(3, 4, ADA, false, 40),
        request(3, 5, ADA, false, 50),
    ];
    let outcome = Ok(Polled {
        user_id: ADA,
        projects: vec![(project(3, "group/p3"), Ok(list))],
        reviews: vec![
            reviewed((3, 2), vec![note(ADA, 5)]),
            reviewed((3, 3), Vec::new()),
            reviewed((3, 4), Vec::new()),
            reviewed((3, 5), vec![note(BOB, 5)]),
        ],
        pipelines: Vec::new(),
    });
    board.apply(outcome);
    let sections = board.sections(ReviewOrder::ByState);
    let order = |list: &[MergeRequest]| list.iter().map(|r| (r.iid, r.review)).collect::<Vec<_>>();
    assert_eq!(
        order(&sections.mine),
        vec![
            (5, ReviewState::ThreadsToAddress(1)),
            (4, ReviewState::WaitingForReview)
        ]
    );
    assert_eq!(
        order(&sections.to_review),
        vec![
            (3, ReviewState::WaitingForReview),
            (2, ReviewState::WaitingOnAuthor),
            (1, ReviewState::Unknown)
        ]
    );
}

#[test]
fn sections_group_by_project_ordered_by_most_urgent_then_path() {
    let mut board = Board::default();
    let mut p4 = request(4, 1, BOB, false, 10);
    p4.project_path = "group/a".to_owned();
    let lists = vec![
        (
            project(3, "group/p3"),
            Ok(vec![
                request(3, 1, BOB, false, 30),
                request(3, 2, BOB, false, 20),
            ]),
        ),
        (project(4, "group/a"), Ok(vec![p4])),
        (
            project(5, "group/p5"),
            Ok(vec![request(5, 1, BOB, false, 40)]),
        ),
    ];
    let outcome = Ok(Polled {
        user_id: ADA,
        projects: lists,
        reviews: vec![
            reviewed((3, 1), Vec::new()),
            reviewed((4, 1), vec![note(ADA, 5)]),
        ],
        pipelines: Vec::new(),
    });
    board.apply(outcome);
    let sections = board.sections(ReviewOrder::ByState);
    let order: Vec<(u64, u64)> = sections.requests().map(|r| (r.project_id, r.iid)).collect();
    assert_eq!(
        order,
        vec![(3, 1), (3, 2), (4, 1), (5, 1)],
        "p3 has one waiting for review; then a (waiting on author) before p5 (unknown)"
    );
    let groups: Vec<usize> = project_groups(&sections.to_review)
        .map(<[MergeRequest]>::len)
        .collect();
    assert_eq!(groups, vec![2, 1, 1]);
    assert_eq!(
        sections.position((4, 1)),
        Some(2),
        "keys follow the drawn order"
    );
}

/// The (project, !iid) of `requests`, in order.
fn keys(requests: &[MergeRequest]) -> Vec<Key> {
    requests.iter().map(|r| (r.project_id, r.iid)).collect()
}

/// `request` with Ada among its reviewers.
fn for_ada(request: MergeRequest) -> MergeRequest {
    let ada = Reviewer {
        id: ADA,
        name: "Ada".to_owned(),
    };
    MergeRequest {
        reviewers: vec![ada],
        ..request
    }
}

#[test]
fn my_reviews_come_first_in_their_project_then_by_state_and_longest_waiting() {
    let mut board = Board::default();
    let list = vec![
        request(3, 1, BOB, false, 10),
        for_ada(request(3, 2, BOB, false, 40)),
        for_ada(request(3, 3, BOB, false, 30)),
        for_ada(request(3, 4, BOB, false, 50)),
        request(3, 5, BOB, false, 5),
    ];
    let outcome = Ok(Polled {
        user_id: ADA,
        projects: vec![(project(3, "group/p3"), Ok(list))],
        reviews: vec![
            reviewed((3, 1), Vec::new()),
            reviewed((3, 4), vec![note(ADA, 5)]),
        ],
        pipelines: Vec::new(),
    });
    board.apply(outcome);
    let by_state = board.sections(ReviewOrder::ByState).to_review;
    assert_eq!(keys(&by_state), [(3, 1), (3, 4), (3, 5), (3, 3), (3, 2)]);
    let mine_first = board.sections(ReviewOrder::MyReviewsFirst).to_review;
    assert_eq!(keys(&mine_first), [(3, 4), (3, 3), (3, 2), (3, 1), (3, 5)]);
}

#[test]
fn projects_holding_my_reviews_come_first_by_their_most_urgent_merge_request() {
    let mut board = Board::default();
    let lists = vec![
        (
            project(3, "group/p3"),
            Ok(vec![request(3, 1, BOB, false, 10)]),
        ),
        (
            project(4, "group/p4"),
            Ok(vec![for_ada(request(4, 1, BOB, false, 20))]),
        ),
        (
            project(5, "group/p5"),
            Ok(vec![
                request(5, 1, BOB, false, 30),
                for_ada(request(5, 2, BOB, false, 40)),
            ]),
        ),
    ];
    let outcome = Ok(Polled {
        user_id: ADA,
        projects: lists,
        reviews: vec![
            reviewed((3, 1), Vec::new()),
            reviewed((4, 1), vec![note(ADA, 5)]),
            reviewed((5, 1), Vec::new()),
        ],
        pipelines: Vec::new(),
    });
    board.apply(outcome);
    let by_state = board.sections(ReviewOrder::ByState).to_review;
    assert_eq!(keys(&by_state), [(3, 1), (5, 1), (5, 2), (4, 1)]);
    let mine_first = board.sections(ReviewOrder::MyReviewsFirst).to_review;
    assert_eq!(
        keys(&mine_first),
        [(5, 2), (5, 1), (4, 1), (3, 1)],
        "p5 comes before p4 for its !1 waiting for review, though Ada reviews its unread !2"
    );
}

#[test]
fn my_reviews_first_leaves_mine_and_a_hidden_draft_alone() {
    let mut board = Board::default();
    let lists = vec![
        (
            project(3, "group/p3"),
            Ok(vec![
                request(3, 1, ADA, false, 10),
                for_ada(request(3, 2, ADA, false, 20)),
                request(3, 3, BOB, false, 30),
            ]),
        ),
        (
            project(4, "group/p4"),
            Ok(vec![
                for_ada(request(4, 1, ADA, false, 40)),
                request(4, 2, BOB, false, 50),
                for_ada(request(4, 3, BOB, true, 60)),
            ]),
        ),
    ];
    board.apply(polled(lists));
    let sections = board.sections(ReviewOrder::MyReviewsFirst);
    assert_eq!(keys(&sections.mine), [(3, 1), (3, 2), (4, 1)]);
    assert_eq!(
        keys(&sections.to_review),
        [(3, 3), (4, 2)],
        "a hidden Draft Ada reviews doesn't bring its project first"
    );
}

#[test]
fn projects_of_equal_urgency_sort_by_path() {
    let mut board = Board::default();
    let mut z = request(3, 1, BOB, false, 10);
    z.project_path = "group/z".to_owned();
    let mut b = request(4, 1, BOB, false, 20);
    b.project_path = "group/b".to_owned();
    let lists = vec![
        (project(3, "group/z"), Ok(vec![z])),
        (project(4, "group/b"), Ok(vec![b])),
    ];
    board.apply(polled(lists));
    let order: Vec<u64> = board
        .sections(ReviewOrder::ByState)
        .requests()
        .map(|r| r.project_id)
        .collect();
    assert_eq!(
        order,
        vec![4, 3],
        "group/b before group/z though less recently updated"
    );
}

#[test]
fn groups_through_counts_the_headers_above_a_row() {
    let list = vec![
        request(3, 1, BOB, false, 1),
        request(3, 2, BOB, false, 2),
        request(4, 1, BOB, false, 3),
    ];
    let through: Vec<usize> = (0..3).map(|index| groups_through(&list, index)).collect();
    assert_eq!(through, vec![1, 1, 2]);
    assert_eq!(groups_through(&[], 0), 0);
}

#[test]
fn only_changed_merge_requests_are_read_and_none_after_a_429() {
    let mut board = Board::default();
    let list = || vec![request(3, 1, BOB, false, 10), request(3, 2, BOB, false, 20)];
    let lists = |list| vec![(project(3, "group/p3"), Ok(list))];
    assert_eq!(
        board.stale_reviews(ADA, &lists(list())),
        vec![(3, 1), (3, 2)]
    );
    board.apply(Ok(Polled {
        user_id: ADA,
        projects: lists(list()),
        reviews: vec![reviewed((3, 1), Vec::new())],
        pipelines: Vec::new(),
    }));
    assert_eq!(board.stale_reviews(ADA, &lists(list())), vec![(3, 2)]);
    let mut changed = list();
    changed[0].updated_at = "later".to_owned();
    assert_eq!(
        board.stale_reviews(ADA, &lists(changed)),
        vec![(3, 1), (3, 2)]
    );
    let mut limited = lists(list());
    limited.push((
        project(4, "a/b"),
        Err(Failure::RateLimited(Duration::from_secs(5))),
    ));
    assert!(board.stale_reviews(ADA, &limited).is_empty());
}

#[test]
fn a_429_on_a_merge_request_delays_the_next_poll_and_closed_ones_lose_their_state() {
    let mut board = Board::default();
    let wait = Duration::from_secs(45);
    board.apply(Ok(Polled {
        user_id: ADA,
        projects: vec![(
            project(3, "group/p3"),
            Ok(vec![request(3, 1, BOB, false, 10)]),
        )],
        reviews: vec![
            reviewed((3, 1), Vec::new()),
            ((3, 9), Err(Failure::RateLimited(wait))),
        ],
        pipelines: Vec::new(),
    }));
    assert_eq!(board.next_delay(Duration::from_secs(300)), Some(wait));
    assert_eq!(
        board.sections(ReviewOrder::ByState).to_review[0].review,
        ReviewState::WaitingForReview
    );
    board.apply(polled(vec![(project(3, "group/p3"), Ok(Vec::new()))]));
    board.apply(polled(vec![(
        project(3, "group/p3"),
        Ok(vec![request(3, 1, BOB, false, 10)]),
    )]));
    assert_eq!(
        board.sections(ReviewOrder::ByState).to_review[0].review,
        ReviewState::Unknown,
        "closed then listed again: read anew"
    );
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

#[test]
fn only_the_users_own_pipelines_are_read_and_none_after_a_429() {
    let mut lists = vec![(
        project(3, "group/p3"),
        Ok(vec![
            request(3, 1, ADA, false, 10),
            request(3, 2, ADA, true, 10),
            request(3, 3, BOB, false, 10),
        ]),
    )];
    assert_eq!(own_requests(ADA, &lists), [(3, 1), (3, 2)]);
    let limited = Failure::RateLimited(Duration::from_secs(9));
    lists.push((project(4, "group/p4"), Err(limited)));
    assert!(own_requests(ADA, &lists).is_empty());
}

#[test]
fn a_failed_pipeline_read_shows_nothing_and_a_429_delays_the_next_poll() {
    let interval = Duration::from_secs(300);
    let wait = Duration::from_secs(900);
    let read = |failure| {
        let list = vec![request(3, 1, ADA, false, 10)];
        let mut board = Board::default();
        board.apply(Ok(Polled {
            user_id: ADA,
            projects: vec![(project(3, "group/p3"), Ok(list))],
            reviews: vec![reviewed((3, 1), Vec::new())],
            pipelines: vec![((3, 1), Err(failure))],
        }));
        board
    };
    let board = read(Failure::Failed("down".to_owned()));
    assert!(board.banner(None).is_empty());
    assert_eq!(board.next_delay(interval), Some(interval));
    let state = board.sections(ReviewOrder::ByState).mine[0].review;
    assert_eq!(state, ReviewState::WaitingForReview);
    let board = read(Failure::RateLimited(wait));
    assert_eq!(board.next_delay(interval), Some(wait));
}
