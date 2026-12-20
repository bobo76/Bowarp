use super::*;
use crate::gitlab::review_state::{Note, ReviewState};

const ADA: u64 = 1;
const BOB: u64 = 2;
const CAROL: u64 = 3;
const HOUR: i64 = 3600;

/// A merge request by `author_id`, opened at 100.
fn request(author_id: u64, draft: bool) -> MergeRequest {
    MergeRequest {
        project_id: 3,
        project_path: "group/app".to_owned(),
        iid: 7,
        title: "Fix the login".to_owned(),
        web_url: String::new(),
        author_id,
        author: "Someone".to_owned(),
        draft,
        created: 100,
        updated_at: String::new(),
        updated: 0,
        review: ReviewState::Unknown,
    }
}

fn thread(resolvable: bool, resolved: bool, notes: &[(u64, i64)]) -> Thread {
    let notes = notes
        .iter()
        .map(|&(author_id, created)| Note {
            author_id,
            author: String::new(),
            created,
        })
        .collect();
    Thread {
        resolvable,
        resolved,
        notes,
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
        marked_ready: None,
    }
}

/// Ada's own merge request, Ada polling.
fn mine(threads: Vec<Thread>, pushes: &[i64]) -> Option<ReminderState> {
    reminder_state(&request(ADA, false), &activity(threads, pushes), ADA)
}

/// Bob's merge request as Ada sees it.
fn bobs(threads: Vec<Thread>, pushes: &[i64]) -> Option<ReminderState> {
    reminder_state(&request(BOB, false), &activity(threads, pushes), ADA)
}

fn reminded(reason: ReminderReason, since: i64) -> Option<ReminderState> {
    Some(ReminderState { reason, since })
}

#[test]
fn someone_elses_merge_request_nobody_reviewed_reminds_since_it_opened() {
    assert_eq!(
        bobs(vec![comment(BOB, 150)], &[100]),
        reminded(ReminderReason::NoReviewYet, 100),
        "the author's own note is no review"
    );
    let reviewed = vec![comment(CAROL, 150)];
    assert_eq!(bobs(reviewed, &[100]), None, "another reviewer wrote");
    assert_eq!(
        mine(Vec::new(), &[100]),
        None,
        "the user's own waits on others"
    );
}

#[test]
fn nobody_reviewed_counts_from_the_last_marked_ready_note() {
    let mut read = activity(Vec::new(), &[100]);
    read.marked_ready = Some(500);
    let state = reminder_state(&request(BOB, false), &read, ADA);
    assert_eq!(state, reminded(ReminderReason::NoReviewYet, 500));
    read.marked_ready = Some(50);
    let state = reminder_state(&request(BOB, false), &read, ADA);
    assert_eq!(
        state,
        reminded(ReminderReason::NoReviewYet, 100),
        "never before it opened"
    );
}

#[test]
fn drafts_never_remind() {
    let unreviewed = activity(Vec::new(), &[100]);
    assert_eq!(reminder_state(&request(BOB, true), &unreviewed, ADA), None);
    let commented = activity(vec![open(&[(BOB, 200)])], &[100]);
    assert_eq!(reminder_state(&request(ADA, true), &commented, ADA), None);
}

#[test]
fn your_turn_while_an_open_thread_waits_for_your_answer() {
    let reviewed = || vec![open(&[(BOB, 200)]), comment(CAROL, 300)];
    assert_eq!(
        mine(reviewed(), &[100]),
        reminded(ReminderReason::YourTurn, 200),
        "since the unanswered note, a comment alone is no thread"
    );
    let answered = vec![open(&[(BOB, 200), (ADA, 350)]), comment(CAROL, 300)];
    assert_eq!(mine(answered, &[100]), None, "answered");
    let pushed_only = reviewed();
    assert_eq!(
        mine(pushed_only, &[100, 250]),
        reminded(ReminderReason::YourTurn, 200),
        "a push alone doesn't answer a thread"
    );
}

#[test]
fn your_turn_ignores_comments_that_are_not_threads() {
    assert_eq!(mine(vec![comment(BOB, 200)], &[100]), None, "an LGTM");
    let resolved = vec![thread(true, true, &[(BOB, 200)])];
    assert_eq!(mine(resolved, &[100]), None, "resolved");
}

#[test]
fn your_turn_starts_again_with_a_second_round_after_you_replied() {
    let second_round = vec![
        open(&[(BOB, 200), (ADA, 300), (BOB, 400)]),
        open(&[(CAROL, 450)]),
    ];
    assert_eq!(
        mine(second_round, &[100]),
        reminded(ReminderReason::YourTurn, 400),
        "Bob's new note, not his first"
    );
    let older_unanswered = vec![
        open(&[(CAROL, 150)]),
        open(&[(BOB, 200), (ADA, 300), (BOB, 400)]),
    ];
    assert_eq!(
        mine(older_unanswered, &[100]),
        reminded(ReminderReason::YourTurn, 150),
        "the earliest unanswered thread"
    );
    let before = vec![comment(ADA, 150), open(&[(BOB, 200)])];
    assert_eq!(
        mine(before, &[100]),
        reminded(ReminderReason::YourTurn, 200),
        "a note before the review is no reply"
    );
}

#[test]
fn open_threads_remind_the_reviewer_once_the_author_moved() {
    let waiting = vec![open(&[(ADA, 200)])];
    assert_eq!(bobs(waiting, &[100]), None, "the author hasn't started");
    let replied = vec![open(&[(ADA, 200), (BOB, 300)])];
    assert_eq!(
        bobs(replied, &[100]),
        reminded(ReminderReason::ThreadsOpen, 300)
    );
    let pushed = vec![open(&[(ADA, 200)]), comment(BOB, 250)];
    assert_eq!(
        bobs(pushed, &[100, 400]),
        reminded(ReminderReason::ThreadsOpen, 400),
        "from the author's last reply or push"
    );
}

#[test]
fn open_threads_ignore_the_authors_replies_to_other_reviewers() {
    let elsewhere = vec![open(&[(ADA, 200)]), open(&[(CAROL, 210), (BOB, 300)])];
    assert_eq!(bobs(elsewhere, &[100]), None, "Bob answered Carol only");
}

#[test]
fn open_threads_need_a_thread_of_the_user_still_open_and_the_author_last() {
    let resolved = vec![thread(true, true, &[(ADA, 200), (BOB, 300)])];
    assert_eq!(bobs(resolved, &[100]), None, "resolved");
    let others = vec![comment(ADA, 200), open(&[(CAROL, 210), (BOB, 300)])];
    assert_eq!(
        bobs(others, &[100]),
        None,
        "the open thread isn't the user's"
    );
    let answered = vec![open(&[(ADA, 200), (BOB, 300)]), comment(ADA, 350)];
    assert_eq!(
        bobs(answered, &[100]),
        None,
        "the user wrote after the author"
    );
    assert_eq!(
        bobs(Vec::new(), &[100, 300]).map(|state| state.reason),
        Some(ReminderReason::NoReviewYet)
    );
}

fn delays(after: u32, again: u32) -> ReminderDelays {
    ReminderDelays {
        after: ReminderHours::new(f64::from(after)),
        again: ReminderHours::new(f64::from(again)),
    }
}

#[test]
fn a_reminder_is_due_after_the_first_delay_then_every_repeat() {
    let state = ReminderState {
        reason: ReminderReason::YourTurn,
        since: 1000,
    };
    let delays = delays(2, 5);
    assert!(!delays.due(state, 1000 + 2 * HOUR - 1, None));
    assert!(delays.due(state, 1000 + 2 * HOUR, None));
    let last = 1000 + 3 * HOUR;
    assert!(!delays.due(state, last + 5 * HOUR - 1, Some(last)));
    assert!(delays.due(state, last + 5 * HOUR, Some(last)));
}

#[test]
fn a_reminder_given_before_the_state_began_does_not_count() {
    let state = ReminderState {
        reason: ReminderReason::ThreadsOpen,
        since: 10 * HOUR,
    };
    let delays = delays(1, 24);
    assert!(delays.due(state, 11 * HOUR, Some(9 * HOUR)));
    assert!(
        !delays.due(state, 10 * HOUR + 1, Some(9 * HOUR)),
        "still the first delay"
    );
}

#[test]
fn reminder_hours_are_whole_clamped_and_a_day_by_default() {
    assert_eq!(ReminderHours::default().hours(), 24);
    assert_eq!(ReminderHours::new(0.0).hours(), 1);
    assert_eq!(ReminderHours::new(500.0).hours(), 168);
    assert_eq!(ReminderHours::new(2.6).hours(), 3);
    assert_eq!(ReminderHours::new(f64::NAN).hours(), 24);
    assert_eq!(ReminderHours::new(2.0).seconds(), 2 * HOUR);
    let read: ReminderHours = serde_json::from_str("48").unwrap();
    assert_eq!(read.hours(), 48);
    assert_eq!(ReminderDelays::default(), delays(24, 24));
}
