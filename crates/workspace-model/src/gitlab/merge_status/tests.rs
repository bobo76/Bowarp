use std::sync::Arc;
use std::time::Duration;

use super::*;
use crate::gitlab::merge_requests::{Board, Failure, Polled, ReviewOrder};
use crate::gitlab::projects::Project;
use crate::gitlab::review_state::{Activity, Key, Note, Thread};

const ADA: u64 = 1;
const BOB: u64 = 2;

fn request(iid: u64, draft: bool, review: ReviewState) -> MergeRequest {
    MergeRequest {
        project_id: 3,
        project_path: "group/app".to_owned(),
        iid,
        title: format!("MR {iid}"),
        web_url: String::new(),
        source_branch: String::new(),
        from_fork: false,
        author_id: ADA,
        author: "Ada".to_owned(),
        reviewers: Vec::new(),
        draft,
        created: 100,
        updated_at: "200".to_owned(),
        updated: 200,
        review,
        approval: None,
        resolved_threads: None,
        reviewer_words: None,
        merge: None,
    }
}

fn status(status: &str) -> MergeStatus {
    MergeStatus::new(Some(status), false, None)
}

/// The row's words of a merge request out of Draft that waits for a review.
fn words(status: &MergeStatus) -> Option<MergeWords> {
    status.words(&request(1, false, ReviewState::WaitingForReview), Some(2))
}

fn text(status: &MergeStatus) -> Option<String> {
    words(status).map(|words| words.text)
}

fn tooltip(status: &MergeStatus) -> String {
    words(status).unwrap().tooltip
}

#[test]
fn each_status_has_its_words_and_the_users_turn_is_accented() {
    for (name, expected, accented) in [
        ("conflict", "Conflicts", true),
        ("broken_status", "Conflicts", true),
        ("need_rebase", "Rebase needed", true),
        ("ci_still_running", "Pipeline running", false),
        ("ci_must_pass", "Pipeline must pass", true),
        ("requested_changes", "Changes requested", false),
        ("not_approved", "2 approvals missing", false),
        ("discussions_not_resolved", "Threads to resolve", true),
        (
            "merge_request_blocked",
            "Blocked by another merge request",
            false,
        ),
        ("blocked_status", "Blocked by another merge request", false),
        ("status_checks_must_pass", "Merge blocked", false),
        ("external_status_checks", "Merge blocked", false),
        ("a_later_one", "Merge blocked", false),
        ("mergeable", "Ready to merge", true),
    ] {
        let words = words(&status(name)).unwrap();
        assert_eq!(
            (words.text.as_str(), words.accented),
            (expected, accented),
            "{name}"
        );
    }
    for silent in ["draft_status", "not_open", "checking", "unchecked"] {
        assert_eq!(words(&status(silent)), None, "{silent}");
    }
}

#[test]
fn the_jobs_come_from_every_known_reason_not_only_the_one_shown() {
    use MergeJob::{FixPipeline, Merge, SolveConflicts};
    let failed = Some(PipelineStage::Failed);
    let jobs = |name, conflicts, stage| {
        let words = words(&MergeStatus::new(Some(name), conflicts, stage)).unwrap();
        words.jobs.into_iter().collect::<Vec<MergeJob>>()
    };
    assert_eq!(jobs("need_rebase", true, None), [SolveConflicts], "one job");
    assert_eq!(
        jobs("conflict", false, failed),
        [SolveConflicts, FixPipeline]
    );
    assert_eq!(jobs("unchecked", false, failed), [FixPipeline]);
    assert_eq!(jobs("mergeable", false, failed), [FixPipeline], "not ready");
    assert_eq!(jobs("mergeable", false, None), [Merge]);
    for waiting in [
        "ci_still_running",
        "ci_must_pass",
        "not_approved",
        "a_later_one",
    ] {
        assert_eq!(jobs(waiting, false, None), [], "{waiting}");
    }
}

#[test]
fn the_first_thing_to_fix_shows_and_the_tooltip_says_all() {
    let failed = Some(PipelineStage::Failed);
    let running = Some(PipelineStage::Running);
    for (name, conflicts, stage, expected, reasons) in [
        (
            "not_approved",
            true,
            failed,
            "Conflicts",
            "conflicts, pipeline failed, 2 approvals missing",
        ),
        ("conflict", true, None, "Conflicts", "conflicts"),
        (
            "need_rebase",
            false,
            failed,
            "Rebase needed",
            "rebase needed, pipeline failed",
        ),
        (
            "ci_must_pass",
            false,
            failed,
            "Pipeline failed",
            "pipeline failed",
        ),
        (
            "ci_must_pass",
            false,
            running,
            "Pipeline running",
            "pipeline running",
        ),
        (
            "ci_still_running",
            false,
            failed,
            "Pipeline failed",
            "pipeline failed",
        ),
        (
            "commits_status",
            true,
            None,
            "Conflicts",
            "conflicts, commits status",
        ),
        ("Odd <1>", true, None, "Conflicts", "conflicts"),
        (
            "draft_status",
            false,
            failed,
            "Pipeline failed",
            "pipeline failed",
        ),
        ("unchecked", true, None, "Conflicts", "conflicts"),
    ] {
        let status = MergeStatus::new(Some(name), conflicts, stage);
        assert_eq!(text(&status).as_deref(), Some(expected), "{name}");
        assert_eq!(
            tooltip(&status),
            format!("Can't be merged yet: {reasons}"),
            "{name}"
        );
    }
}

#[test]
fn a_failed_or_running_pipeline_wins_over_mergeable() {
    let with = |stage| MergeStatus::new(Some("mergeable"), false, Some(stage));
    let failed = with(PipelineStage::Failed);
    assert_eq!(text(&failed).as_deref(), Some("Pipeline failed"));
    assert_eq!(
        tooltip(&failed),
        "The last pipeline failed. GitLab would still merge it"
    );
    let running = with(PipelineStage::Running);
    assert_eq!(text(&running).as_deref(), Some("Pipeline running"));
    assert_eq!(
        tooltip(&running),
        "The pipeline is still running. GitLab would already merge it"
    );
    let passed = with(PipelineStage::Passed);
    assert_eq!(text(&passed).as_deref(), Some("Ready to merge"));
    assert_eq!(tooltip(&passed), "GitLab says it can be merged");
}

#[test]
fn an_unknown_reason_is_named_only_when_plain() {
    let named = tooltip(&status("status_checks_must_pass"));
    assert_eq!(named, "GitLab's reason: status checks must pass");
    for odd in ["Odd", "a-b", "x1", "", "_"] {
        assert_eq!(
            tooltip(&status(odd)),
            "GitLab gives no known reason",
            "{odd}"
        );
    }
}

#[test]
fn missing_approvals_are_counted_when_gitlab_says_how_many() {
    let request = request(1, false, ReviewState::WaitingForReview);
    let text = |left| status("not_approved").words(&request, left).unwrap().text;
    assert_eq!(text(Some(1)), "1 approval missing");
    assert_eq!(text(Some(3)), "3 approvals missing");
    assert_eq!(text(Some(0)), "Approval missing");
    assert_eq!(text(None), "Approval missing");
}

#[test]
fn threads_to_resolve_show_only_when_the_state_doesnt_say_it() {
    let threads = status("discussions_not_resolved");
    let words = |status: &MergeStatus, review| status.words(&request(1, false, review), None);
    for says_it in [
        ReviewState::ThreadsToAddress(1),
        ReviewState::WaitingOnReviewers,
    ] {
        assert_eq!(words(&threads, says_it), None);
        let failed = PipelineStage::Failed;
        let both = MergeStatus::new(Some("discussions_not_resolved"), false, Some(failed));
        let tooltip = words(&both, says_it).unwrap().tooltip;
        assert_eq!(
            tooltip,
            "Can't be merged yet: pipeline failed, threads to resolve"
        );
    }
    for silent in [ReviewState::NoOpenThreads, ReviewState::Unknown] {
        assert_eq!(words(&threads, silent).unwrap().text, "Threads to resolve");
    }
}

#[test]
fn a_draft_shows_what_blocks_it_but_is_never_ready() {
    let draft = request(1, true, ReviewState::WaitingForReview);
    assert_eq!(status("mergeable").words(&draft, None), None);
    assert_eq!(status("mergeable").ready(&draft), Some(false));
    assert_eq!(status("draft_status").ready(&draft), Some(false));
    assert!(status("conflict").words(&draft, None).is_some());
}

#[test]
fn a_draft_is_not_ready_even_before_gitlab_computed_it() {
    let draft = request(1, true, ReviewState::WaitingForReview);
    let shown = request(1, false, ReviewState::WaitingForReview);
    for name in ["checking", "unchecked"] {
        assert_eq!(status(name).ready(&draft), Some(false), "{name}");
        assert_eq!(status(name).ready(&shown), None, "{name}, not a Draft");
    }
}

#[test]
fn before_gitlab_15_6_only_conflicts_and_the_pipeline_show() {
    let old = |conflicts, stage| MergeStatus::new(None, conflicts, stage);
    let request = request(1, false, ReviewState::NoOpenThreads);
    assert_eq!(text(&old(true, None)).as_deref(), Some("Conflicts"));
    let failed = old(false, Some(PipelineStage::Failed));
    assert_eq!(text(&failed).as_deref(), Some("Pipeline failed"));
    let passed = old(false, Some(PipelineStage::Passed));
    assert_eq!(text(&passed), None, "never ready");
    assert!(!passed.keeps_last_words());
    for status in [old(true, None), failed, passed] {
        assert_eq!(status.ready(&request), None);
    }
}

#[test]
fn it_is_ready_only_once_gitlab_computed_it_and_not_while_something_known_blocks_it() {
    let request = request(1, false, ReviewState::NoOpenThreads);
    let ready = |status: &MergeStatus| status.ready(&request);
    assert_eq!(ready(&status("mergeable")), Some(true));
    let failed = MergeStatus::new(Some("mergeable"), false, Some(PipelineStage::Failed));
    assert_eq!(ready(&failed), Some(false));
    for blocked in ["not_approved", "discussions_not_resolved", "a_later_one"] {
        assert_eq!(ready(&status(blocked)), Some(false), "{blocked}");
    }
    for unsaid in [
        "checking",
        "unchecked",
        "preparing",
        "approvals_syncing",
        "not_open",
    ] {
        assert_eq!(ready(&status(unsaid)), None, "{unsaid}");
    }
    let unchecked = |conflicts, stage| MergeStatus::new(Some("unchecked"), conflicts, stage);
    assert_eq!(ready(&unchecked(true, None)), Some(false));
    for stage in [PipelineStage::Failed, PipelineStage::Running] {
        assert_eq!(ready(&unchecked(false, Some(stage))), Some(false));
    }
    assert_eq!(ready(&unchecked(false, Some(PipelineStage::Passed))), None);
}

/// A poll for Ada listing `requests`, with the activities and merge statuses read.
fn polled(
    requests: Vec<MergeRequest>,
    reviews: Vec<(Key, Activity)>,
    checks: Vec<(Key, Result<MergeStatus, Failure>)>,
) -> Polled {
    let project = Project {
        id: 3,
        path: "group/app".to_owned(),
        folder: None,
    };
    let checks = checks.into_iter().map(|(key, status)| {
        let pipeline = None;
        (key, status.map(|status| MergeChecks { pipeline, status }))
    });
    Polled {
        user_id: ADA,
        projects: vec![(project, Ok(requests))],
        reviews: reviews
            .into_iter()
            .map(|(key, activity)| (key, Ok(activity)))
            .collect(),
        checks: checks.collect(),
    }
}

fn mine(board: &Board) -> Vec<(u64, Option<String>)> {
    let text = |merge: Option<Arc<MergeWords>>| merge.map(|merge| merge.text.clone());
    board
        .sections(ReviewOrder::ByState)
        .mine
        .into_iter()
        .map(|request| (request.iid, text(request.merge)))
        .collect()
}

#[test]
fn the_row_keeps_its_words_while_gitlab_computes_or_a_read_fails() {
    let list = |draft| vec![request(1, draft, ReviewState::Unknown)];
    let mut board = Board::default();
    let mut shown = |draft, status| {
        board.apply(Ok(polled(list(draft), Vec::new(), vec![((3, 1), status)])));
        mine(&board).remove(0).1
    };
    let conflicts = || MergeStatus::new(Some("unchecked"), true, None);
    let down = Failure::Failed("down".to_owned());
    let limited = Failure::RateLimited(Duration::from_secs(9));
    let ready = Some("Ready to merge".to_owned());
    assert_eq!(shown(false, Ok(status("unchecked"))), None, "nothing yet");
    assert_eq!(shown(false, Ok(status("mergeable"))), ready);
    assert_eq!(shown(false, Ok(status("checking"))), ready);
    assert_eq!(shown(false, Err(down)), ready);
    assert_eq!(shown(false, Err(limited)), ready);
    assert_eq!(shown(true, Ok(status("unchecked"))), None, "a Draft since");
    assert_eq!(shown(false, Ok(conflicts())).as_deref(), Some("Conflicts"));
    assert_eq!(shown(false, Ok(status("draft_status"))), None);
}

#[test]
fn a_kept_pipeline_text_goes_once_the_pipeline_contradicts_it() {
    use PipelineStage::{Failed, Other, Passed, Running};
    let shown = |(name, stage), now| {
        let last = MergeStatus::new(Some(name), false, stage);
        let kept = MergeStatus::new(Some("unchecked"), false, now).after(Some(last));
        kept.and_then(|status| text(&status))
    };
    for (last, now, expected) in [
        (("ci_still_running", Some(Running)), Some(Passed), None),
        (("ci_still_running", Some(Passed)), Some(Passed), None),
        (("mergeable", Some(Running)), Some(Passed), None),
        (("mergeable", Some(Failed)), None, None),
        (("unchecked", Some(Failed)), Some(Other), None),
        (("ci_must_pass", Some(Other)), Some(Passed), None),
        (
            ("ci_must_pass", Some(Other)),
            Some(Other),
            Some("Pipeline must pass"),
        ),
        (("ci_must_pass", None), None, Some("Pipeline must pass")),
        (("ci_still_running", None), None, Some("Pipeline running")),
        (
            ("not_approved", Some(Running)),
            Some(Passed),
            Some("2 approvals missing"),
        ),
        (
            ("need_rebase", Some(Failed)),
            Some(Passed),
            Some("Rebase needed"),
        ),
        (("mergeable", Some(Passed)), None, Some("Ready to merge")),
        (("conflict", None), Some(Running), Some("Pipeline running")),
    ] {
        assert_eq!(shown(last, now).as_deref(), expected, "{last:?} {now:?}");
    }
}

#[test]
fn the_board_drops_a_running_pipeline_that_passed_while_gitlab_computes() {
    let mut board = Board::default();
    let mut shown = |stage| {
        let status = MergeStatus::new(Some("unchecked"), false, Some(stage));
        let list = vec![request(1, false, ReviewState::Unknown)];
        board.apply(Ok(polled(list, Vec::new(), vec![((3, 1), Ok(status))])));
        mine(&board).remove(0).1
    };
    let running = shown(PipelineStage::Running);
    assert_eq!(running.as_deref(), Some("Pipeline running"));
    assert_eq!(shown(PipelineStage::Passed), None);
}

#[test]
fn another_user_or_an_unsubscribed_project_forgets_the_words() {
    let read = || {
        let checks = vec![((3, 1), Ok(status("mergeable")))];
        polled(
            vec![request(1, false, ReviewState::Unknown)],
            Vec::new(),
            checks,
        )
    };
    let mut board = Board::default();
    board.apply(Ok(read()));
    let bobs = Polled {
        user_id: BOB,
        checks: Vec::new(),
        ..read()
    };
    board.apply(Ok(bobs));
    let sections = board.sections(ReviewOrder::ByState);
    assert_eq!(sections.to_review[0].merge, None);
    let mut board = Board::default();
    board.apply(Ok(read()));
    board.retain_projects(&[]);
    board.retain_projects(&[3]);
    let unread = Polled {
        checks: Vec::new(),
        ..read()
    };
    board.apply(Ok(unread));
    assert_eq!(mine(&board), [(1, None)]);
}

#[test]
fn the_count_of_missing_approvals_comes_from_the_approvals_read() {
    let activity = Activity {
        approvals_left: Some(1),
        ..Activity::default()
    };
    let list = || vec![request(1, false, ReviewState::Unknown)];
    let checks = || vec![((3, 1), Ok(status("not_approved")))];
    let mut board = Board::default();
    board.apply(Ok(polled(list(), vec![((3, 1), activity)], checks())));
    let missing = Some("1 approval missing".to_owned());
    assert_eq!(mine(&board), [(1, missing.clone())]);
    board.apply(Ok(polled(list(), Vec::new(), checks())));
    assert_eq!(mine(&board), [(1, missing)], "not read again");
}

#[test]
fn a_merge_waiting_on_the_user_sorts_after_the_threads_to_address() {
    let list = (1..=5)
        .map(|iid| request(iid, false, ReviewState::Unknown))
        .collect();
    let thread = Thread {
        resolvable: true,
        notes: vec![Note {
            author_id: BOB,
            created: 150,
            ..Note::default()
        }],
        ..Thread::default()
    };
    let threads = Activity {
        threads: vec![thread],
        ..Activity::default()
    };
    // 1 waits for review, 2 on approvals, 3 is ready, 4 has conflicts, 5 a thread to address.
    let quiet = |iid| ((3, iid), Activity::default());
    let reviews = vec![quiet(1), quiet(2), quiet(3), ((3, 5), threads)];
    let checks = [(2, "not_approved"), (3, "mergeable"), (4, "conflict")]
        .map(|(iid, name)| ((3, iid), Ok(status(name))));
    let mut board = Board::default();
    board.apply(Ok(polled(list, reviews, checks.into())));
    let order: Vec<u64> = mine(&board).into_iter().map(|(iid, _)| iid).collect();
    assert_eq!(order, [5, 3, 4, 1, 2]);
}

#[test]
fn a_project_with_a_merge_waiting_on_the_user_comes_first() {
    let waiting = request(1, false, ReviewState::Unknown);
    let ready = MergeRequest {
        project_id: 4,
        project_path: "group/lib".to_owned(),
        ..request(2, false, ReviewState::Unknown)
    };
    let lib = Project {
        id: 4,
        path: "group/lib".to_owned(),
        folder: None,
    };
    let reviews = vec![((3, 1), Activity::default()), ((4, 2), Activity::default())];
    let checks = vec![((4, 2), Ok(status("mergeable")))];
    let mut poll = polled(vec![waiting], reviews, checks);
    poll.projects.push((lib, Ok(vec![ready])));
    let mut board = Board::default();
    board.apply(Ok(poll));
    let order: Vec<u64> = mine(&board).into_iter().map(|(iid, _)| iid).collect();
    assert_eq!(order, [2, 1]);
}
