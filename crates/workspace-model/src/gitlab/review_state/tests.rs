use std::time::Duration;

use super::*;
use crate::gitlab::connection::Headers;
use crate::gitlab::reviewers::Reviewer;

const URL: &str = "https://gitlab.example.com";
const ADA: u64 = 1;
const BOB: u64 = 2;
const CAROL: u64 = 3;
const KEY: Key = (3, 7);

fn answer(status: u16, body: &str) -> HttpOutcome {
    HttpOutcome::Answer {
        status,
        body: body.to_owned(),
        headers: Headers::default(),
    }
}

fn request(author_id: u64, draft: bool, updated_at: &str) -> MergeRequest {
    MergeRequest {
        project_id: KEY.0,
        project_path: "group/app".to_owned(),
        iid: KEY.1,
        title: "Fix the login".to_owned(),
        web_url: format!("{URL}/group/app/-/merge_requests/7"),
        source_branch: String::new(),
        from_fork: false,
        author_id,
        author: "Someone".to_owned(),
        reviewers: Vec::new(),
        draft,
        created: 0,
        updated_at: updated_at.to_owned(),
        updated: 0,
        review: ReviewState::Unknown,
        approval: None,
        resolved_threads: None,
        reviewer_words: None,
        merge: None,
    }
}

/// A thread of `notes` (author, time), oldest first.
fn thread(resolvable: bool, resolved: bool, notes: &[(u64, i64)]) -> Thread {
    Thread {
        resolvable,
        resolved,
        notes: notes
            .iter()
            .map(|&(author_id, created)| Note {
                author_id,
                created,
                ..Note::default()
            })
            .collect(),
        ..Thread::default()
    }
}

fn open(notes: &[(u64, i64)]) -> Thread {
    thread(true, false, notes)
}

fn comment(author_id: u64, created: i64) -> Thread {
    thread(false, false, &[(author_id, created)])
}

fn activity(threads: Vec<Thread>, pushes: &[i64]) -> Activity {
    Activity {
        threads,
        pushes: pushes.to_vec(),
        ..Activity::default()
    }
}

/// The threads of a page of discussions read.
fn threads(page: Page<Discussion>) -> Vec<Thread> {
    page.items
        .into_iter()
        .filter_map(|discussion| discussion.thread)
        .collect()
}

/// The state of Ada's merge request (Mine, Ada polling).
fn mine(threads: Vec<Thread>) -> ReviewState {
    review_state(&request(ADA, false, "t"), &activity(threads, &[10]), ADA)
}

/// The state of Bob's merge request as Ada sees it (To review).
fn to_review(threads: Vec<Thread>, pushes: &[i64]) -> ReviewState {
    review_state(&request(BOB, false, "t"), &activity(threads, pushes), ADA)
}

const DISCUSSIONS: &str = r#"[
  {"id":"a","individual_note":false,"notes":[
    {"id":1,"type":"DiffNote","author":{"id":2,"username":"bob"},
     "created_at":"2026-12-01T10:00:00Z","system":false,"resolvable":true,"resolved":false},
    {"id":2,"author":{"id":1},"created_at":"2026-12-01T11:00:00Z","system":false,
     "resolvable":true,"resolved":false}]},
  {"id":"b","individual_note":true,"notes":[
    {"id":3,"author":{"id":1},"created_at":"2026-12-02T10:00:00Z","system":true,
     "resolvable":false}]},
  {"id":"c","individual_note":true,"notes":[
    {"id":4,"author":{"id":3},"created_at":"2026-12-02T12:00:00Z","system":false,
     "resolvable":false,"resolved":false}]},
  {"id":"d","individual_note":false,"notes":[
    {"id":5,"author":{"id":3},"created_at":"2026-12-03T10:00:00Z","system":false,
     "resolvable":true,"resolved":true},
    {"id":6,"author":{"id":1},"created_at":"2026-12-03T11:00:00Z","system":true,
     "resolvable":false}]}
]"#;

#[test]
fn discussions_read_without_system_notes_and_resolvability_comes_from_the_notes() {
    let page = discussions_answer(answer(200, DISCUSSIONS), URL).unwrap();
    assert_eq!(page.next_page, None);
    let at = merge_requests::seconds;
    let mut with_username = open(&[
        (BOB, at("2026-12-01T10:00:00Z")),
        (ADA, at("2026-12-01T11:00:00Z")),
    ]);
    with_username.notes[0].username = "bob".to_owned();
    assert_eq!(
        threads(page),
        vec![
            with_username,
            comment(CAROL, at("2026-12-02T12:00:00Z")),
            thread(true, true, &[(CAROL, at("2026-12-03T10:00:00Z"))]),
        ],
        "a thread of system notes only goes"
    );
}

#[test]
fn a_resolved_thread_says_who_resolved_its_last_note_when_gitlab_does() {
    let read = |resolutions: [&str; 2]| {
        let note = |resolution: &str| {
            format!(
                r#"{{"author":{{"id":2}},"created_at":"2026-12-01T10:00:00Z","resolvable":true,
                    "resolved":true{resolution}}}"#
            )
        };
        let body = format!(r#"[{{"notes":[{}]}}]"#, resolutions.map(note).join(","));
        let thread = threads(discussions_answer(answer(200, &body), URL).unwrap()).remove(0);
        assert!(thread.resolved);
        (thread.resolved_by, thread.resolved_at)
    };
    let by_bob = r#","resolved_by":{"id":2,"name":"Bob"},"resolved_at":"2026-12-02T10:00:00Z""#;
    let by_carol = r#","resolved_by":{"id":3},"resolved_at":"2026-12-03T10:00:00.5Z""#;
    let at = merge_requests::seconds("2026-12-03T10:00:00Z");
    assert_eq!(read([by_carol, by_bob]), (Some(CAROL), Some(at)));
    assert_eq!(read(["", ""]), (None, None), "not sent");
    let unknown = r#","resolved_by":null,"resolved_at":null"#;
    assert_eq!(read([unknown, unknown]), (None, None));
    let untimed = r#","resolved_by":{"id":2}"#;
    assert_eq!(read([untimed, untimed]), (Some(BOB), None));
}

#[test]
fn without_times_every_resolved_thread_must_be_someone_elses() {
    let resolved = |resolved_by, resolved_at| Thread {
        resolved_by,
        resolved_at,
        ..thread(true, true, &[(BOB, 1)])
    };
    let by_other = |threads| activity(threads, &[]).last_resolved_by_other(ADA);
    assert!(!by_other(vec![comment(BOB, 1)]), "nothing resolved");
    assert!(by_other(vec![
        resolved(Some(BOB), None),
        resolved(Some(CAROL), None)
    ]));
    assert!(!by_other(vec![
        resolved(Some(BOB), None),
        resolved(Some(ADA), None)
    ]));
    assert!(by_other(vec![
        resolved(Some(ADA), Some(5)),
        resolved(Some(BOB), Some(6))
    ]));
    assert!(!by_other(vec![
        resolved(Some(ADA), Some(6)),
        resolved(Some(BOB), Some(6))
    ]));
}

#[test]
fn the_last_marked_ready_system_note_is_kept() {
    let body = r#"[
      {"notes":[{"author":{"id":2},"created_at":"2026-12-01T10:00:00Z","system":true,
        "body":"marked this merge request as **ready**"}]},
      {"notes":[{"author":{"id":2},"created_at":"2026-12-02T10:00:00Z","system":true,
        "body":"marked this merge request as **draft**"}]},
      {"notes":[{"author":{"id":2},"created_at":"2026-12-03T10:00:00Z","system":true,
        "body":"marked this merge request as **ready**"}]},
      {"notes":[{"author":{"id":3},"created_at":"2026-12-04T10:00:00Z","system":false,
        "body":"marked this merge request as **ready**"}]}
    ]"#;
    let page = discussions_answer(answer(200, body), URL).unwrap();
    let activity = Activity::new(page.items, vec![5]);
    assert_eq!(
        activity.marked_ready,
        Some(merge_requests::seconds("2026-12-03T10:00:00Z")),
        "the latest ready system note; a draft one or a comment quoting it doesn't count"
    );
    assert_eq!(activity.threads.len(), 1, "only the comment is a thread");
    assert_eq!(activity.pushes, vec![5]);
    let none = Activity::new(threads_only(), Vec::new());
    assert_eq!(none.marked_ready, None);
}

fn threads_only() -> Vec<Discussion> {
    vec![Discussion {
        thread: Some(comment(ADA, 1)),
        marked_ready: None,
        approval_notes: Vec::new(),
    }]
}

#[test]
fn approval_notes_read_from_system_notes_only() {
    let body = r#"[
      {"notes":[{"author":{"id":1},"created_at":"2026-12-01T10:00:00Z","system":true,
        "body":"approved this merge request"}]},
      {"notes":[{"author":{"id":3},"created_at":"2026-12-02T10:00:00Z","system":true,
        "body":"unapproved this merge request"}]},
      {"notes":[{"author":{"id":2},"created_at":"2026-12-03T10:00:00Z","system":false,
        "body":"approved this merge request"}]}
    ]"#;
    let page = discussions_answer(answer(200, body), URL).unwrap();
    let note = |user_id, at, approved| ApprovalNote {
        user_id,
        created: merge_requests::seconds(at),
        approved,
        ..ApprovalNote::default()
    };
    assert_eq!(
        Activity::new(page.items, Vec::new()).approval_notes,
        [
            note(ADA, "2026-12-01T10:00:00Z", true),
            note(CAROL, "2026-12-02T10:00:00Z", false)
        ]
    );
}

#[test]
fn versions_read_as_push_times_page_by_page() {
    let body = r#"[{"id":2,"head_commit_sha":"b","created_at":"2026-12-02T10:00:00Z"},
                   {"id":1,"head_commit_sha":"a","created_at":"2026-12-01T10:00:00Z"}]"#;
    let outcome = HttpOutcome::Answer {
        status: 200,
        body: body.to_owned(),
        headers: Headers {
            next_page: Some("2".to_owned()),
            ..Headers::default()
        },
    };
    let page = versions_answer(outcome, URL).unwrap();
    assert_eq!(page.next_page, Some(2));
    assert_eq!(
        page.items,
        vec![
            merge_requests::seconds("2026-12-02T10:00:00Z"),
            merge_requests::seconds("2026-12-01T10:00:00Z")
        ]
    );
}

#[test]
fn failed_reads_say_why() {
    assert_eq!(
        discussions_answer(answer(404, ""), URL),
        Err(Failure::Failed("not found, or no access".to_owned()))
    );
    assert!(matches!(
        versions_answer(answer(200, "<html>"), URL),
        Err(Failure::Failed(_))
    ));
    assert!(matches!(
        versions_answer(answer(429, ""), URL),
        Err(Failure::RateLimited(_))
    ));
}

#[test]
fn the_paths_ask_for_the_largest_pages() {
    assert_eq!(
        discussions_path(KEY, 2),
        "/api/v4/projects/3/merge_requests/7/discussions?per_page=100&page=2"
    );
    assert_eq!(
        versions_path(KEY, 1),
        "/api/v4/projects/3/merge_requests/7/versions?per_page=100&page=1"
    );
}

#[test]
fn mine_waits_for_review_until_someone_else_writes() {
    assert_eq!(mine(Vec::new()), ReviewState::WaitingForReview);
    let own = vec![comment(ADA, 20), open(&[(ADA, 30)])];
    assert_eq!(
        mine(own),
        ReviewState::WaitingForReview,
        "only the author's notes"
    );
}

#[test]
fn mine_counts_open_threads_whose_last_note_is_not_the_users() {
    let one = vec![open(&[(BOB, 20)]), thread(true, true, &[(BOB, 21)])];
    assert_eq!(
        mine(one),
        ReviewState::ThreadsToAddress(1),
        "a resolved one is not counted"
    );
    let two = vec![
        open(&[(BOB, 20)]),
        open(&[(CAROL, 21), (ADA, 22), (CAROL, 23)]),
    ];
    assert_eq!(
        mine(two),
        ReviewState::ThreadsToAddress(2),
        "the reviewer answered back"
    );
}

#[test]
fn mine_waits_on_reviewers_once_the_user_replied_last_in_each_open_thread() {
    let replied = vec![open(&[(BOB, 20), (ADA, 21)]), comment(CAROL, 22)];
    assert_eq!(mine(replied), ReviewState::WaitingOnReviewers);
    let own_note_to_self = vec![open(&[(ADA, 20)]), comment(BOB, 21)];
    assert_eq!(
        mine(own_note_to_self),
        ReviewState::WaitingOnReviewers,
        "a thread only the user wrote in is not one to address"
    );
    let own_answered = vec![open(&[(ADA, 20), (BOB, 21)])];
    assert_eq!(
        mine(own_answered),
        ReviewState::ThreadsToAddress(1),
        "a reviewer's reply in a thread the user started counts"
    );
}

#[test]
fn mine_has_no_open_threads_once_reviewed_and_resolved() {
    let resolved = vec![thread(true, true, &[(BOB, 20)]), comment(BOB, 21)];
    assert_eq!(mine(resolved), ReviewState::NoOpenThreads);
}

#[test]
fn a_draft_of_mine_gets_the_same_states() {
    let draft = request(ADA, true, "t");
    let threads = activity(vec![open(&[(BOB, 20)])], &[10]);
    assert_eq!(
        review_state(&draft, &threads, ADA),
        ReviewState::ThreadsToAddress(1)
    );
    let quiet = activity(Vec::new(), &[10]);
    assert_eq!(
        review_state(&draft, &quiet, ADA),
        ReviewState::WaitingForReview
    );
}

#[test]
fn to_review_waits_for_review_until_someone_but_the_author_writes() {
    assert_eq!(
        to_review(Vec::new(), &[10, 50]),
        ReviewState::WaitingForReview
    );
    let author_only = vec![comment(BOB, 20), open(&[(BOB, 21)])];
    assert_eq!(to_review(author_only, &[10]), ReviewState::WaitingForReview);
}

#[test]
fn to_review_is_reviewed_by_others_while_the_user_wrote_nothing() {
    let others = vec![comment(CAROL, 20)];
    assert_eq!(
        to_review(others, &[10, 30]),
        ReviewState::ReviewedByOthers,
        "a bot's or a CI note counts as a reviewer's too"
    );
}

/// Bob's merge request with Ada an assigned reviewer.
fn asked_of_ada(updated_at: &str) -> MergeRequest {
    let ada = Reviewer {
        id: ADA,
        name: "Ada".to_owned(),
    };
    MergeRequest {
        reviewers: vec![ada],
        ..request(BOB, false, updated_at)
    }
}

#[test]
fn to_review_waits_for_an_assigned_reviewers_review_whoever_else_reviewed() {
    let state = |read: &Activity| review_state(&asked_of_ada("t"), read, ADA);
    let mut read = activity(vec![comment(CAROL, 20)], &[10, 30]);
    assert_eq!(state(&read), ReviewState::WaitingForReview);
    read.threads.push(comment(ADA, 40));
    assert_eq!(state(&read), ReviewState::WaitingOnAuthor);
    let read = approved(activity(vec![comment(CAROL, 20)], &[10]), &[(ADA, None)]);
    assert_eq!(state(&read), ReviewState::ApprovedByYou);
}

#[test]
fn to_review_waits_on_the_author_until_a_push_after_the_users_last_note() {
    let noted = || vec![open(&[(ADA, 20)]), comment(ADA, 30)];
    assert_eq!(to_review(noted(), &[10]), ReviewState::WaitingOnAuthor);
    assert_eq!(
        to_review(noted(), &[10, 30]),
        ReviewState::WaitingOnAuthor,
        "a push in the same second is not after"
    );
    assert_eq!(to_review(noted(), &[10, 31]), ReviewState::ToRecheck);
    assert_eq!(
        to_review(noted(), &[10, 25]),
        ReviewState::WaitingOnAuthor,
        "pushed between the user's notes"
    );
}

#[test]
fn to_review_is_to_recheck_when_the_author_replied_in_a_thread_the_user_wrote_in() {
    let replied = vec![open(&[(ADA, 20), (BOB, 25)])];
    assert_eq!(to_review(replied, &[10]), ReviewState::ToRecheck);
    let elsewhere = vec![open(&[(ADA, 20)]), open(&[(CAROL, 21), (BOB, 25)])];
    assert_eq!(
        to_review(elsewhere, &[10]),
        ReviewState::WaitingOnAuthor,
        "a reply in another reviewer's thread"
    );
    let before = vec![open(&[(ADA, 20), (BOB, 25)]), comment(ADA, 30)];
    assert_eq!(
        to_review(before, &[10]),
        ReviewState::WaitingOnAuthor,
        "the user wrote again after the reply"
    );
}

/// A thread of `notes` resolved at `at` by `by`, as far as GitLab says.
fn resolved(notes: &[(u64, i64)], at: Option<i64>, by: Option<u64>) -> Thread {
    Thread {
        resolved_at: at,
        resolved_by: by,
        ..thread(true, true, notes)
    }
}

/// How many of Ada's threads on Bob's merge request were dealt with (none: not all).
fn dealt_with(threads: Vec<Thread>) -> Option<usize> {
    activity(threads, &[10]).threads_dealt_with(BOB, ADA)
}

#[test]
fn threads_are_dealt_with_once_each_is_resolved_or_answered_by_the_author() {
    let by_bob = || resolved(&[(ADA, 20)], Some(40), Some(BOB));
    let answered = || open(&[(ADA, 21), (BOB, 41)]);
    assert_eq!(dealt_with(vec![by_bob(), answered()]), Some(2));
    let by_carol = resolved(&[(ADA, 20)], Some(40), Some(CAROL));
    assert_eq!(dealt_with(vec![by_carol]), Some(1), "resolved by anyone");
    let left = open(&[(ADA, 22), (CAROL, 42)]);
    assert_eq!(
        dealt_with(vec![by_bob(), left]),
        None,
        "a third person's answer"
    );
    let third_last = open(&[(ADA, 22), (BOB, 41), (CAROL, 42)]);
    assert_eq!(
        dealt_with(vec![third_last]),
        Some(1),
        "nor does it undo the author's"
    );
    let asked_again = open(&[(ADA, 20), (BOB, 30), (ADA, 31)]);
    assert_eq!(dealt_with(vec![by_bob(), asked_again]), None);
}

#[test]
fn only_resolvable_threads_the_user_wrote_in_are_dealt_with() {
    let by_bob = || resolved(&[(ADA, 20)], Some(40), Some(BOB));
    let ignored = || vec![comment(ADA, 21), open(&[(CAROL, 22)])];
    assert_eq!(dealt_with(ignored()), None, "nothing to deal with");
    let with_one = [ignored(), vec![by_bob()]].concat();
    assert_eq!(dealt_with(with_one), Some(1));
    let noted_later = vec![by_bob(), comment(ADA, 40)];
    assert_eq!(
        dealt_with(noted_later),
        None,
        "not after the user's last note"
    );
}

#[test]
fn threads_the_user_or_nobody_known_resolved_last_are_not_dealt_with() {
    let answered = || open(&[(ADA, 20), (BOB, 40)]);
    let with = |at, by| dealt_with(vec![answered(), resolved(&[(ADA, 20)], at, by)]);
    assert_eq!(with(Some(41), Some(ADA)), None, "the user's last move");
    assert_eq!(with(Some(40), Some(ADA)), None, "in the same second");
    assert_eq!(with(Some(39), Some(ADA)), Some(2), "the author moved last");
    assert_eq!(with(Some(30), None), None, "nobody known");
    assert_eq!(with(None, Some(BOB)), None, "no time");
}

#[test]
fn to_review_is_to_recheck_once_all_the_users_threads_are_resolved_without_a_push() {
    let by_bob = || resolved(&[(ADA, 20)], Some(40), Some(BOB));
    let one_left = vec![by_bob(), open(&[(ADA, 21)])];
    assert_eq!(to_review(one_left, &[10]), ReviewState::WaitingOnAuthor);
    assert_eq!(
        to_review(vec![by_bob(), by_bob()], &[10]),
        ReviewState::ToRecheck
    );
    let by_user = vec![resolved(&[(ADA, 20)], Some(40), Some(ADA))];
    assert_eq!(to_review(by_user, &[10]), ReviewState::WaitingOnAuthor);
}

/// `activity` with these users' approvals standing since a time, as far as GitLab says.
fn approved(activity: Activity, approvals: &[(u64, Option<i64>)]) -> Activity {
    let approver = |&(id, approved_at): &(u64, Option<i64>)| Approver {
        id,
        approved_at,
        ..Approver::default()
    };
    Activity {
        approvers: approvals.iter().map(approver).collect(),
        ..activity
    }
}

/// Ada's approval note at a time, no approval standing.
fn approval_removed(activity: Activity, created: i64) -> Activity {
    Activity {
        approval_notes: vec![ApprovalNote {
            user_id: ADA,
            created,
            approved: true,
            ..ApprovalNote::default()
        }],
        ..activity
    }
}

/// The state of Bob's merge request as Ada sees it, from `activity`.
fn bobs(activity: &Activity) -> ReviewState {
    review_state(&request(BOB, false, "t"), activity, ADA)
}

#[test]
fn to_review_is_approved_by_you_until_a_push_after_the_approval() {
    let with = |pushes: &[i64]| approved(activity(Vec::new(), pushes), &[(ADA, Some(30))]);
    assert_eq!(bobs(&with(&[10, 30])), ReviewState::ApprovedByYou);
    assert_eq!(bobs(&with(&[10, 31])), ReviewState::ToRecheck);
    let undated = approved(activity(Vec::new(), &[10, 90]), &[(ADA, None)]);
    assert_eq!(bobs(&undated), ReviewState::ApprovedByYou, "no false alarm");
}

#[test]
fn replies_and_threads_dealt_with_call_back_only_after_a_note_newer_than_the_approval() {
    let threads = |note| {
        let answered = open(&[(ADA, note), (BOB, 40)]);
        vec![answered, resolved(&[(ADA, note)], Some(41), Some(BOB))]
    };
    let with = |note| approved(activity(threads(note), &[10]), &[(ADA, Some(30))]);
    assert_eq!(bobs(&with(20)), ReviewState::ApprovedByYou);
    assert_eq!(bobs(&with(35)), ReviewState::ToRecheck);
    let commented = approved(activity(vec![comment(ADA, 35)], &[10]), &[(ADA, Some(30))]);
    assert_eq!(bobs(&commented), ReviewState::ApprovedByYou);
}

#[test]
fn a_removed_approval_still_dates_the_users_review() {
    let removed = |pushes: &[i64]| approval_removed(activity(Vec::new(), pushes), 30);
    assert_eq!(bobs(&removed(&[10, 40])), ReviewState::ToRecheck);
    assert_eq!(bobs(&removed(&[10])), ReviewState::WaitingOnAuthor);
}

#[test]
fn an_approval_by_someone_else_is_a_review() {
    let by_carol = approved(activity(Vec::new(), &[10]), &[(CAROL, None)]);
    assert_eq!(bobs(&by_carol), ReviewState::ReviewedByOthers);
    let by_author = approved(activity(Vec::new(), &[10]), &[(BOB, None)]);
    assert_eq!(bobs(&by_author), ReviewState::WaitingForReview);
    let mine = review_state(&request(ADA, false, "t"), &by_carol, ADA);
    assert_eq!(mine, ReviewState::NoOpenThreads);
}

#[test]
fn system_notes_count_for_nobody() {
    let body = r#"[{"notes":[{"author":{"id":1},"created_at":"2026-12-01T10:00:00Z",
        "system":false}]},{"notes":[{"author":{"id":2},"created_at":"2026-12-02T10:00:00Z",
        "system":true}]}]"#;
    let threads = threads(discussions_answer(answer(200, body), URL).unwrap());
    let pushes = [merge_requests::seconds("2026-11-30T10:00:00Z")];
    assert_eq!(
        to_review(threads, &pushes),
        ReviewState::WaitingOnAuthor,
        "the author's system note (a commit added, a label) is not a reply"
    );
}

#[test]
fn labels_read_as_text_with_an_icon_and_only_the_first_states_and_recheck_are_accented() {
    assert_eq!(
        ReviewState::ThreadsToAddress(1).text(),
        "1 thread to address"
    );
    assert_eq!(
        ReviewState::ThreadsToAddress(3).text(),
        "3 threads to address"
    );
    assert_eq!(ReviewState::Unknown.text(), "State unknown");
    assert_eq!(ReviewState::ToRecheck.icon(), StateIcon::Recheck);
    assert!(ReviewState::ThreadsToAddress(2).accented_in_mine());
    assert!(ReviewState::WaitingForReview.accented_in_to_review());
    assert!(
        !ReviewState::WaitingForReview.accented_in_mine(),
        "second in Mine"
    );
    assert!(ReviewState::ToRecheck.accented_in_to_review());
    assert!(!ReviewState::WaitingOnAuthor.accented_in_to_review());
    assert!(!ReviewState::NoOpenThreads.accented_in_mine());
    assert_eq!(ReviewState::ApprovedByYou.text(), "Approved by you");
    assert_eq!(ReviewState::ApprovedByYou.icon(), StateIcon::Check);
    assert!(!ReviewState::ApprovedByYou.accented_in_to_review());
}

#[test]
fn states_rank_what_waits_on_the_user_first() {
    let mine = [
        ReviewState::ThreadsToAddress(1),
        ReviewState::WaitingForReview,
        ReviewState::WaitingOnReviewers,
        ReviewState::NoOpenThreads,
        ReviewState::Unknown,
    ];
    let to_review = [
        ReviewState::WaitingForReview,
        ReviewState::ToRecheck,
        ReviewState::WaitingOnAuthor,
        ReviewState::ReviewedByOthers,
        ReviewState::ApprovedByYou,
        ReviewState::Unknown,
    ];
    for order in [&mine[..], &to_review[..]] {
        assert!(order.windows(2).all(|pair| pair[0].rank() < pair[1].rank()));
    }
}

fn read(
    states: &mut ReviewStates,
    mr: &MergeRequest,
    result: Result<Activity, Failure>,
) -> Option<Failure> {
    states.apply(ADA, vec![(KEY, result)], |key| (key == KEY).then_some(mr))
}

#[test]
fn a_merge_request_is_read_again_only_once_it_or_the_user_changed() {
    let mut states = ReviewStates::default();
    let mr = request(BOB, false, "2026-12-01T10:00:00Z");
    assert!(states.needs_reading(&mr, ADA), "never read");
    read(
        &mut states,
        &mr,
        Ok(activity(vec![comment(CAROL, 20)], &[10])),
    );
    assert_eq!(states.state(KEY), ReviewState::ReviewedByOthers);
    assert!(!states.needs_reading(&mr, ADA));
    assert!(states.needs_reading(&mr, CAROL), "another user");
    let changed = request(BOB, false, "2026-12-02T10:00:00Z");
    assert!(states.needs_reading(&changed, ADA));
    assert!(
        !states.needs_reading(&request(BOB, true, "new"), ADA),
        "others' Drafts are hidden"
    );
    assert!(
        states.needs_reading(&request(ADA, true, "new"), ADA),
        "own Drafts list"
    );
}

#[test]
fn my_own_merge_requests_are_read_every_poll() {
    let mut states = ReviewStates::default();
    let mine = request(ADA, false, "2026-12-01T10:00:00Z");
    read(
        &mut states,
        &mine,
        Ok(activity(vec![open(&[(BOB, 20)])], &[10])),
    );
    assert_eq!(states.state(KEY), ReviewState::ThreadsToAddress(1));
    assert!(
        states.needs_reading(&mine, ADA),
        "resolving a thread may leave updated_at as it was"
    );
}

#[test]
fn others_are_read_every_poll_while_a_thread_the_user_wrote_in_is_open() {
    let mr = request(BOB, false, "a");
    let read_again = |thread| {
        let mut states = ReviewStates::default();
        read(&mut states, &mr, Ok(activity(vec![thread], &[10])));
        states.needs_reading(&mr, ADA)
    };
    assert!(read_again(open(&[(ADA, 20)])));
    assert!(!read_again(open(&[(CAROL, 20)])), "not the user's");
    assert!(!read_again(comment(ADA, 20)), "nothing to resolve");
    assert!(!read_again(resolved(&[(ADA, 20)], Some(40), Some(BOB))));
    let mut states = ReviewStates::default();
    let theirs = || Ok(activity(vec![open(&[(ADA, 20)])], &[10]));
    read(&mut states, &mr, theirs());
    assert!(
        !states.needs_reading(&request(BOB, true, "a"), ADA),
        "a Draft"
    );
    read(&mut states, &mr, Err(Failure::Failed("down".to_owned())));
    let kept = states.entries[&KEY].resolved_threads;
    assert!(kept.is_some_and(ResolvedThreads::any_open), "kept");
}

#[test]
fn becoming_a_reviewer_or_no_longer_one_reads_again_without_an_update() {
    let mut states = ReviewStates::default();
    let reviewed = || Ok(activity(vec![comment(CAROL, 20)], &[10]));
    let (theirs, asked) = (request(BOB, false, "a"), asked_of_ada("a"));
    read(&mut states, &theirs, reviewed());
    assert_eq!(states.state(KEY), ReviewState::ReviewedByOthers);
    assert!(states.reminder(KEY).is_none());
    assert!(states.needs_reading(&asked, ADA));
    read(&mut states, &asked, reviewed());
    assert_eq!(states.state(KEY), ReviewState::WaitingForReview);
    assert!(states.reminder(KEY).is_some());
    assert!(!states.needs_reading(&asked, ADA), "read once");
    assert!(states.needs_reading(&theirs, ADA));
}

#[test]
fn a_failed_read_after_becoming_a_reviewer_is_read_again_until_one_is_good() {
    let reviewed = || Ok(activity(vec![comment(CAROL, 20)], &[10]));
    let (theirs, asked) = (request(BOB, false, "a"), asked_of_ada("a"));
    let failures = [
        Failure::Failed("down".to_owned()),
        Failure::RateLimited(Duration::from_secs(30)),
    ];
    for failure in failures {
        let mut states = ReviewStates::default();
        read(&mut states, &theirs, reviewed());
        read(&mut states, &asked, Err(failure));
        assert_eq!(states.state(KEY), ReviewState::ReviewedByOthers, "kept");
        assert!(states.needs_reading(&asked, ADA));
        read(&mut states, &asked, reviewed());
        assert_eq!(states.state(KEY), ReviewState::WaitingForReview);
        assert!(!states.needs_reading(&asked, ADA));
    }
}

#[test]
fn a_failed_read_keeps_the_last_state_and_is_read_again() {
    let mut states = ReviewStates::default();
    let mr = request(BOB, false, "a");
    read(&mut states, &mr, Ok(activity(Vec::new(), &[10])));
    let failed = Err(Failure::Failed("not found, or no access".to_owned()));
    assert_eq!(read(&mut states, &mr, failed), None);
    assert_eq!(states.state(KEY), ReviewState::WaitingForReview);
    let reason = states.reminder(KEY).map(|reminder| reminder.state.reason);
    assert_eq!(
        reason,
        Some(reminders::ReminderReason::NoReviewYet),
        "and its reminder"
    );
    assert!(states.reminders(ADA).contains_key(&KEY));
    assert!(states.reminders(CAROL).is_empty(), "read for another user");
    assert!(states.needs_reading(&mr, ADA));
    let wait = Failure::RateLimited(Duration::from_secs(30));
    let mut fresh = ReviewStates::default();
    assert_eq!(read(&mut fresh, &mr, Err(wait.clone())), Some(wait));
    assert_eq!(fresh.state(KEY), ReviewState::Unknown);
}

#[test]
fn another_user_forgets_the_states_and_unlisted_ones_go() {
    let mut states = ReviewStates::default();
    let mr = request(BOB, false, "a");
    read(&mut states, &mr, Ok(activity(Vec::new(), &[10])));
    states.apply(CAROL, Vec::new(), |_| None);
    assert_eq!(states.state(KEY), ReviewState::Unknown);
    read(&mut states, &mr, Ok(activity(Vec::new(), &[10])));
    states.retain(|key| key != KEY);
    assert_eq!(states.state(KEY), ReviewState::Unknown);
}

#[test]
fn the_users_resolved_threads_are_counted_in_to_review_and_a_failed_read_keeps_them() {
    let mut states = ReviewStates::default();
    let theirs = request(BOB, false, "a");
    let threads = || vec![thread(true, true, &[(ADA, 20)]), open(&[(ADA, 21)])];
    let text = |states: &ReviewStates| states.resolved_threads(KEY).map(ResolvedThreads::text);
    assert_eq!(text(&states), None, "never read");
    read(&mut states, &theirs, Ok(activity(threads(), &[10])));
    assert_eq!(states.state(KEY), ReviewState::WaitingOnAuthor);
    assert_eq!(text(&states).as_deref(), Some("1 of 2 resolved"));
    let before = states.entries[&KEY].clone();
    read(
        &mut states,
        &theirs,
        Err(Failure::Failed("down".to_owned())),
    );
    assert_eq!(text(&states).as_deref(), Some("1 of 2 resolved"));
    let kept = Entry {
        updated_at: None,
        ..before
    };
    assert_eq!(states.entries[&KEY], kept, "all but the time read is kept");
    read(&mut states, &theirs, Ok(activity(threads(), &[10, 30])));
    assert_eq!(states.state(KEY), ReviewState::ToRecheck);
    assert_eq!(text(&states).as_deref(), Some("1 of 2 resolved"));
    let mine = request(ADA, false, "a");
    read(&mut states, &mine, Ok(activity(threads(), &[10])));
    assert_eq!(text(&states), None, "not in Mine");
}

#[test]
fn approvers_read_as_the_rows_words_and_a_failed_read_keeps_them() {
    let mut states = ReviewStates::default();
    let mr = request(BOB, false, "a");
    let by = |users: &[(u64, Option<i64>)], pushes: &[i64]| {
        Ok(approved(activity(Vec::new(), pushes), users))
    };
    let (you, carol) = ((ADA, Some(20)), (CAROL, None));
    read(&mut states, &mr, by(&[you, carol], &[10]));
    let text = |states: &ReviewStates| states.approval(KEY).map(|approval| approval.text.clone());
    assert_eq!(text(&states).as_deref(), Some("Approved by you and 1"));
    assert_eq!(states.state(KEY), ReviewState::ApprovedByYou);
    read(&mut states, &mr, Err(Failure::Failed("down".to_owned())));
    assert_eq!(text(&states).as_deref(), Some("Approved by you and 1"));
    read(&mut states, &mr, by(&[you], &[10]));
    assert_eq!(text(&states), None, "the state says it");
    read(&mut states, &mr, by(&[you], &[10, 30]));
    assert_eq!(states.state(KEY), ReviewState::ToRecheck);
    assert_eq!(text(&states).as_deref(), Some("Approved by you"));
    read(&mut states, &mr, Ok(activity(Vec::new(), &[10])));
    assert_eq!(text(&states), None, "nobody approves any more");
}
