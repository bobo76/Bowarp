use super::*;
use crate::gitlab::approvals::{ApprovalNote, Approver};
use crate::gitlab::review_state::{Note, Thread};

const ADA: u64 = 1;
const BOB: u64 = 2;
const CAROL: u64 = 3;

fn standing(id: u64, approved_at: Option<i64>) -> Approver {
    Approver {
        id,
        approved_at,
        ..Approver::default()
    }
}

fn approval_note(user_id: u64, created: i64, approved: bool) -> ApprovalNote {
    ApprovalNote {
        user_id,
        created,
        approved,
        ..ApprovalNote::default()
    }
}

/// One thread of `notes` (author, time) and Bob's pushes at 10 and 400.
fn activity(notes: &[(u64, i64)]) -> Activity {
    let note = |&(author_id, created): &(u64, i64)| Note {
        author_id,
        created,
        ..Note::default()
    };
    Activity {
        threads: vec![Thread {
            notes: notes.iter().map(note).collect(),
            ..Thread::default()
        }],
        pushes: vec![10, 400],
        ..Activity::default()
    }
}

/// [`activity`] with Ada's approval standing since `approved_at`, as far as GitLab says.
fn approved(notes: &[(u64, i64)], approved_at: Option<i64>) -> Activity {
    Activity {
        approvers: vec![standing(ADA, approved_at)],
        ..activity(notes)
    }
}

#[test]
fn the_last_review_is_the_newer_of_the_note_and_the_approval() {
    let last = |activity: Activity| activity.last_review_by(ADA);
    assert_eq!(last(activity(&[(BOB, 20)])), None);
    assert_eq!(last(activity(&[(ADA, 20)])), Some(LastReview::Note(20)));
    let on_top = approved(&[(ADA, 20)], Some(30));
    assert_eq!(on_top.last_review_time(ADA), Some(30));
    assert_eq!(last(on_top), Some(LastReview::Approval(30)));
    let commented_after = approved(&[(ADA, 40)], Some(30));
    assert_eq!(commented_after.last_review_time(ADA), Some(40));
    assert_eq!(last(commented_after), Some(LastReview::Note(40)));
    let same_second = approved(&[(ADA, 30)], Some(30));
    assert_eq!(last(same_second), Some(LastReview::Approval(30)));
}

#[test]
fn an_approval_dates_from_the_newer_of_its_own_time_and_its_note() {
    let noted = |approved_at| Activity {
        approval_notes: vec![approval_note(ADA, 32, true), approval_note(BOB, 90, true)],
        ..approved(&[], approved_at)
    };
    assert_eq!(noted(Some(30)).last_review_time(ADA), Some(32));
    assert_eq!(noted(Some(33)).last_review_time(ADA), Some(33));
    assert_eq!(noted(None).last_review_time(ADA), Some(32));
    let removed = Activity {
        approvers: Vec::new(),
        ..noted(None)
    };
    assert_eq!(removed.last_review_by(ADA), Some(LastReview::Approval(32)));
    assert!(!removed.approved_by(ADA));
}

#[test]
fn a_withdrawn_approval_is_as_if_never_given_until_given_again() {
    let mut read = activity(&[]);
    read.approval_notes = vec![approval_note(ADA, 30, true), approval_note(ADA, 40, false)];
    assert_eq!(read.last_review_by(ADA), None);
    assert!(!read.reviewed(BOB));
    read.approval_notes.push(approval_note(ADA, 50, true));
    assert_eq!(read.last_review_by(ADA), Some(LastReview::Approval(50)));
    read.approval_notes.push(approval_note(ADA, 50, false));
    assert_eq!(read.last_review_by(ADA), None, "the later one read wins");
}

#[test]
fn an_approval_given_again_ignores_the_notes_of_the_withdrawn_one() {
    let mut read = approved(&[], Some(50));
    read.approval_notes = vec![approval_note(ADA, 30, true), approval_note(ADA, 40, false)];
    let last = read.last_review_by(ADA);
    assert_eq!(
        last,
        Some(LastReview::Approval(50)),
        "its note not written yet"
    );
    read.approval_notes.push(approval_note(ADA, 52, true));
    assert_eq!(read.last_review_by(ADA), Some(LastReview::Approval(52)));
}

#[test]
fn an_undated_approval_has_no_move_after_it_even_over_a_note() {
    let undated = approved(&[(ADA, 20), (BOB, 30)], None);
    let last = undated.last_review_by(ADA);
    assert_eq!(last, Some(LastReview::UndatedApproval));
    assert_eq!(undated.last_review_time(ADA), Some(20), "the note's");
    assert!(undated.moves_since_review(BOB, ADA).is_empty());
}

#[test]
fn only_a_push_is_a_move_after_an_approval_but_replies_count_after_a_note() {
    let replied = [(ADA, 20), (BOB, 350)];
    let moves = activity(&replied).moves_since_review(BOB, ADA);
    assert_eq!(moves, [350, 400]);
    let moves = approved(&replied, Some(30)).moves_since_review(BOB, ADA);
    assert_eq!(moves, [400]);
    let commented_after = approved(&[(ADA, 40), (BOB, 350)], Some(30));
    assert_eq!(commented_after.moves_since_review(BOB, ADA), [350, 400]);
}

#[test]
fn an_approval_by_anyone_but_the_author_is_a_review() {
    let by = |id| Activity {
        approvers: vec![standing(id, None)],
        ..Activity::default()
    };
    assert!(by(CAROL).reviewed(BOB));
    assert!(!by(BOB).reviewed(BOB), "the author's own");
    let removed_by_a_push = Activity {
        approval_notes: vec![approval_note(CAROL, 30, true)],
        ..Activity::default()
    };
    assert!(removed_by_a_push.reviewed(BOB));
}
