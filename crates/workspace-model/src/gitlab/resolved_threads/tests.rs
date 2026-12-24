use super::*;
use crate::gitlab::review_state::{Note, Thread};

const ADA: u64 = 1;
const BOB: u64 = 2;

fn thread(resolvable: bool, resolved: bool, authors: &[u64]) -> Thread {
    let note = |&author_id: &u64| Note {
        author_id,
        author: String::new(),
        created: 20,
    };
    Thread {
        resolvable,
        resolved,
        notes: authors.iter().map(note).collect(),
        ..Thread::default()
    }
}

/// Ada's threads among `threads`.
fn of_ada(threads: Vec<Thread>) -> Option<ResolvedThreads> {
    let activity = Activity {
        threads,
        ..Activity::default()
    };
    ResolvedThreads::of(&activity, ADA)
}

#[test]
fn only_the_resolvable_threads_the_user_wrote_in_count() {
    let threads = of_ada(vec![
        thread(true, true, &[ADA]),
        thread(true, false, &[BOB, ADA]),
        thread(true, false, &[ADA, BOB]),
        thread(true, true, &[BOB]),
        thread(false, false, &[ADA]),
    ])
    .unwrap();
    assert_eq!(threads.text(), "1 of 3 resolved");
    assert_eq!(threads.tooltip(), "Threads you wrote in: 1 of 3 resolved");
    assert!(threads.any_open());
}

#[test]
fn none_and_all_resolved_are_counted_too() {
    let none = of_ada(vec![thread(true, false, &[ADA])]).unwrap();
    assert_eq!(
        (none.text().as_str(), none.any_open()),
        ("0 of 1 resolved", true)
    );
    let all = of_ada(vec![thread(true, true, &[ADA]); 5]).unwrap();
    assert_eq!(
        (all.text().as_str(), all.any_open()),
        ("5 of 5 resolved", false)
    );
}

#[test]
fn without_a_resolvable_thread_of_the_user_there_is_no_count() {
    assert_eq!(of_ada(Vec::new()), None);
    assert_eq!(of_ada(vec![thread(false, false, &[ADA])]), None);
    assert_eq!(of_ada(vec![thread(true, false, &[BOB])]), None);
}

#[test]
fn only_the_states_after_the_users_comments_show_it() {
    let threads = of_ada(vec![thread(true, true, &[ADA])]).unwrap();
    let shown = [ReviewState::ToRecheck, ReviewState::WaitingOnAuthor];
    assert!(shown.into_iter().all(|state| threads.shown_in(state)));
    let hidden = [
        ReviewState::ThreadsToAddress(1),
        ReviewState::WaitingForReview,
        ReviewState::WaitingOnReviewers,
        ReviewState::ReviewedByOthers,
        ReviewState::NoOpenThreads,
        ReviewState::Unknown,
    ];
    assert!(!hidden.into_iter().any(|state| threads.shown_in(state)));
}

#[test]
fn approved_by_you_shows_it_only_while_a_thread_is_open() {
    let resolved = of_ada(vec![thread(true, true, &[ADA])]).unwrap();
    assert!(!resolved.shown_in(ReviewState::ApprovedByYou));
    let open = of_ada(vec![thread(true, false, &[ADA])]).unwrap();
    assert!(open.shown_in(ReviewState::ApprovedByYou));
}
