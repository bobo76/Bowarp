use super::*;
use crate::gitlab::approvals::{ApprovalNote, Approver};
use crate::gitlab::review_state::{Note, ReviewState};
use crate::gitlab::reviewers::Reviewer;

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
        source_branch: String::new(),
        from_fork: false,
        author_id,
        author: "Someone".to_owned(),
        reviewers: Vec::new(),
        draft,
        created: 100,
        updated_at: String::new(),
        updated: 0,
        review: ReviewState::Unknown,
        approval: None,
        resolved_threads: None,
        reviewer_words: None,
        merge: None,
    }
}

fn thread(resolvable: bool, resolved: bool, notes: &[(u64, i64)]) -> Thread {
    let notes = notes
        .iter()
        .map(|&(author_id, created)| Note {
            author_id,
            created,
            ..Note::default()
        })
        .collect();
    Thread {
        resolvable,
        resolved,
        notes,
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
        "from the author's push after the user's note"
    );
}

#[test]
fn open_threads_keep_their_start_while_the_author_moves_on() {
    let start = reminded(ReminderReason::ThreadsOpen, 300);
    let asked = || vec![open(&[(ADA, 200)])];
    assert_eq!(bobs(asked(), &[100, 300]), start);
    assert_eq!(bobs(asked(), &[500, 400, 300, 100]), start, "more pushes");
    let answered = vec![open(&[(ADA, 200), (BOB, 350)])];
    assert_eq!(bobs(answered, &[100, 300, 400]), start, "and a reply");
    let replied_first = vec![open(&[(ADA, 200), (BOB, 300)])];
    assert_eq!(bobs(replied_first, &[100, 400]), start, "a reply, a push");
}

#[test]
fn open_threads_ignore_a_move_in_the_same_second_as_the_users_note() {
    let asked = || vec![open(&[(ADA, 200)])];
    assert_eq!(bobs(asked(), &[100, 200]), None, "a push");
    let replied = vec![open(&[(ADA, 200), (BOB, 200)])];
    assert_eq!(bobs(replied, &[100]), None, "a reply");
    assert_eq!(
        bobs(asked(), &[100, 200, 300]),
        reminded(ReminderReason::ThreadsOpen, 300)
    );
}

#[test]
fn open_threads_start_again_after_a_new_note_of_the_user() {
    let reviewed_again = || vec![open(&[(ADA, 200), (BOB, 300), (ADA, 450)])];
    assert_eq!(bobs(reviewed_again(), &[100, 400]), None);
    assert_eq!(
        bobs(reviewed_again(), &[100, 400, 500, 600]),
        reminded(ReminderReason::ThreadsOpen, 500)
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

#[test]
fn an_approval_dated_or_not_ends_no_review_yet() {
    for approval in [(ADA, Some(200)), (ADA, None), (CAROL, None)] {
        let read = approved(activity(Vec::new(), &[100, 300]), &[approval]);
        assert_eq!(reminder_state(&request(BOB, false), &read, ADA), None);
    }
}

#[test]
fn open_threads_wait_for_a_push_after_the_users_approval() {
    let moved = |approved_at, pushes: &[i64]| {
        let threads = vec![open(&[(ADA, 200), (BOB, 450)])];
        let read = approved(activity(threads, pushes), &[(ADA, approved_at)]);
        reminder_state(&request(BOB, false), &read, ADA)
    };
    assert_eq!(moved(Some(400), &[100, 300]), None, "a reply alone");
    assert_eq!(
        moved(Some(400), &[100, 300, 500]),
        reminded(ReminderReason::ThreadsOpen, 500)
    );
    assert_eq!(moved(None, &[100, 500]), None, "nothing known after it");
}

/// Bob's merge request, opened at 100, with Ada an assigned reviewer.
fn asked_of_ada(draft: bool) -> MergeRequest {
    let ada = Reviewer {
        id: ADA,
        name: "Ada".to_owned(),
    };
    MergeRequest {
        reviewers: vec![ada],
        ..request(BOB, draft)
    }
}

#[test]
fn others_reviews_keep_an_assigned_reviewers_reminder_and_its_start() {
    let mut read = activity(Vec::new(), &[100]);
    let unreviewed = reminder_state(&asked_of_ada(false), &read, ADA);
    assert_eq!(unreviewed, reminded(ReminderReason::NoReviewYet, 100));
    read.threads = vec![open(&[(CAROL, 200), (BOB, 250)])];
    let commented = reminder_state(&asked_of_ada(false), &read, ADA);
    assert_eq!(commented, unreviewed, "a comment by Carol");
    let read = approved(read, &[(CAROL, Some(260))]);
    let approved_by_carol = reminder_state(&asked_of_ada(false), &read, ADA);
    assert_eq!(approved_by_carol, unreviewed, "her approval");
    assert_eq!(reminder_state(&asked_of_ada(true), &read, ADA), None);
    assert_eq!(reminder_state(&asked_of_ada(false), &read, CAROL), None);
}

#[test]
fn an_assigned_reviewers_note_or_approval_ends_no_review_yet() {
    let others = || vec![comment(CAROL, 150)];
    let noted = activity([others(), vec![comment(ADA, 200)]].concat(), &[100]);
    assert_eq!(reminder_state(&asked_of_ada(false), &noted, ADA), None);
    for approved_at in [Some(200), None] {
        let read = approved(activity(others(), &[100, 300]), &[(ADA, approved_at)]);
        assert_eq!(reminder_state(&asked_of_ada(false), &read, ADA), None);
    }
}

#[test]
fn an_approval_a_push_removed_ends_no_review_yet_but_a_withdrawn_one_does_not() {
    let mut read = activity(vec![comment(CAROL, 150)], &[100, 300]);
    let note = |created, approved| ApprovalNote {
        user_id: ADA,
        created,
        approved,
        ..ApprovalNote::default()
    };
    read.approval_notes = vec![note(200, true)];
    assert_eq!(reminder_state(&asked_of_ada(false), &read, ADA), None);
    read.approval_notes.push(note(250, false));
    assert_eq!(
        reminder_state(&asked_of_ada(false), &read, ADA),
        reminded(ReminderReason::NoReviewYet, 100)
    );
}

#[test]
fn an_assigned_reviewers_reminder_says_when_only_others_reviewed() {
    let text = |threads| {
        let found = reminder(&asked_of_ada(false), &activity(threads, &[100]), ADA);
        found.unwrap().text(100 + 3 * 24 * HOUR)
    };
    assert_eq!(text(Vec::new()), "Reminder: no review yet, ready for 3 d");
    assert_eq!(
        text(vec![comment(CAROL, 150)]),
        "Reminder: not reviewed by you yet, ready for 3 d"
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

fn named(author_id: u64, created: i64, name: &str) -> Note {
    Note {
        author_id,
        author: name.to_owned(),
        created,
        ..Note::default()
    }
}

#[test]
fn a_reminder_names_who_or_what_it_waits_on() {
    let day = 24 * HOUR;
    let unreviewed = activity(Vec::new(), &[100]);
    let theirs = reminder(&request(BOB, false), &unreviewed, ADA).unwrap();
    assert_eq!(
        theirs.text(100 + 3 * day),
        "Reminder: no review yet, ready for 3 d"
    );
    let mut asked = open(&[]);
    asked.notes = vec![named(BOB, 200, "Bob")];
    let mine = reminder(&request(ADA, false), &activity(vec![asked], &[100]), ADA).unwrap();
    assert_eq!(
        mine.text(200 + 2 * day),
        "Reminder: your turn, Bob commented 2 d ago"
    );
    let threads = vec![open(&[(ADA, 200), (BOB, 300)]), open(&[(ADA, 250)])];
    let replied = reminder(&request(BOB, false), &activity(threads, &[100]), ADA).unwrap();
    assert_eq!(
        replied.text(300 + day),
        "Reminder: Someone replied 1 d ago, 2 threads still open"
    );
    let pushed = activity(vec![open(&[(ADA, 200)])], &[100, 400]);
    let pushed = reminder(&request(BOB, false), &pushed, ADA).unwrap();
    assert_eq!(
        pushed.text(400 + 5 * HOUR),
        "Reminder: Someone pushed 5 h ago, 1 thread still open"
    );
    let first_move = |reply, pushes: &[i64]| {
        let read = activity(vec![open(&[(ADA, 200), (BOB, reply)])], pushes);
        let found = reminder(&request(BOB, false), &read, ADA).unwrap();
        found.text(300 + day)
    };
    let pushed_first = "Reminder: Someone pushed 1 d ago, 1 thread still open";
    assert_eq!(first_move(400, &[100, 300]), pushed_first);
    assert_eq!(first_move(300, &[100, 300]), pushed_first, "a push wins");
    assert_eq!(
        first_move(300, &[100, 400]),
        "Reminder: Someone replied 1 d ago, 1 thread still open"
    );
}

#[test]
fn a_poll_takes_the_reminders_it_read_and_keeps_the_others() {
    let listed = |draft| {
        let mut second = request(BOB, draft);
        second.iid = 8;
        vec![request(BOB, false), second]
    };
    let kept_one = Reminder {
        state: ReminderState {
            reason: ReminderReason::NoReviewYet,
            since: 50,
        },
        detail: ReminderDetail::NoReviewYet,
    };
    let kept: Reminders = [((3, 8), Arc::new(kept_one.clone()))].into();
    let polled = |draft| Polled {
        user_id: ADA,
        projects: vec![(
            crate::gitlab::projects::Project {
                id: 3,
                path: "group/app".to_owned(),
                folder: None,
            },
            Ok(listed(draft)),
        )],
        reviews: vec![((3, 7), Ok(activity(vec![comment(CAROL, 150)], &[100])))],
        checks: Vec::new(),
    };
    let found = poll_reminders(&polled(false), &kept);
    assert!(!found.contains_key(&(3, 7)), "read: reviewed, no reminder");
    assert_eq!(found.get(&(3, 8)).map(|kept| &**kept), Some(&kept_one));
    assert!(
        poll_reminders(&polled(true), &kept).is_empty(),
        "a Draft drops its kept reminder"
    );
}
