use super::*;
use crate::gitlab::approvals::{self, ApprovalNote, Approver};
use crate::gitlab::connection::{Headers, HttpOutcome};
use crate::gitlab::merge_requests::MergeRequest;
use crate::gitlab::projects::Project;
use crate::gitlab::reminders::reminder;
use crate::gitlab::review_state::{Note, NoteTimes, ReviewState, discussions_answer, review_state};
use crate::gitlab::seen::{AlertKind, Reminding, SeenState};

const URL: &str = "https://gitlab.example.com";
const ADA: u64 = 1;
const BOB: u64 = 2;
const CAROL: u64 = 3;
const SONAR: u64 = 4;
const KEY: Key = (10, 1);

fn username(id: u64) -> String {
    let name = match id {
        ADA => "ada",
        BOB => "bob",
        CAROL => "carol",
        _ => "SonarQube",
    };
    name.to_owned()
}

fn note((author_id, created): (u64, i64)) -> Note {
    Note {
        author_id,
        author: format!("User {author_id}"),
        username: username(author_id),
        created,
    }
}

/// An open thread of notes (author, time).
fn thread(notes: &[(u64, i64)]) -> Thread {
    Thread {
        resolvable: true,
        notes: notes.iter().copied().map(note).collect(),
        ..Thread::default()
    }
}

fn threads(threads: Vec<Thread>) -> Activity {
    Activity {
        threads,
        ..Activity::default()
    }
}

fn request(author_id: u64) -> MergeRequest {
    MergeRequest {
        project_id: KEY.0,
        project_path: "group/app".to_owned(),
        iid: KEY.1,
        title: "Fix the login".to_owned(),
        web_url: String::new(),
        source_branch: String::new(),
        from_fork: false,
        author_id,
        author: format!("User {author_id}"),
        reviewers: Vec::new(),
        draft: false,
        created: 5,
        updated_at: String::new(),
        updated: 5,
        review: ReviewState::Unknown,
        approval: None,
        resolved_threads: None,
        reviewer_words: None,
        merge: None,
    }
}

/// Ada's poll of the merge request by `author_id`.
fn polled(author_id: u64, activity: Activity) -> Polled {
    let project = Project {
        id: KEY.0,
        path: "group/app".to_owned(),
        folder: None,
    };
    Polled {
        user_id: ADA,
        projects: vec![(project, Ok(vec![request(author_id)]))],
        reviews: vec![(KEY, Ok(activity))],
        checks: Vec::new(),
    }
}

/// `activity` of the merge request by `author_id`, with `names` ignored in Ada's poll.
fn ignoring(names: &str, author_id: u64, activity: Activity) -> Activity {
    let mut polled = polled(author_id, activity).without_ignored(&IgnoredUsers::parse(names));
    polled.reviews.remove(0).1.unwrap()
}

/// What is left of `given` on the merge request by `author_id` with SonarQube ignored.
fn left(author_id: u64, given: Vec<Thread>) -> Vec<Thread> {
    ignoring("sonarqube", author_id, threads(given)).threads
}

fn state(author_id: u64, activity: &Activity) -> ReviewState {
    review_state(&request(author_id), activity, ADA)
}

#[test]
fn usernames_are_read_between_commas_trimmed_without_at_and_in_any_case() {
    let users = |names: &[&str]| IgnoredUsers(names.iter().map(|&name| name.into()).collect());
    let read = IgnoredUsers::parse(" SonarQube, @ci-bot ,, @ ,sonarqube,");
    assert_eq!(read, users(&["ci-bot", "sonarqube"]));
    assert_eq!(IgnoredUsers::parse("@@twice"), users(&["@twice"]));
    for empty in ["", "  ", ",", "@"] {
        assert!(IgnoredUsers::parse(empty).is_empty(), "{empty:?}");
    }
}

#[test]
fn only_whole_usernames_match() {
    let given = threads(vec![thread(&[(SONAR, 10)])]);
    for names in ["sonar", "sonar*", "User 4", "sonarqube2"] {
        assert_eq!(ignoring(names, ADA, given.clone()), given, "{names}");
    }
    assert!(ignoring("@SONARQUBE", ADA, given).threads.is_empty());
}

#[test]
fn a_note_without_a_username_is_never_ignored() {
    let mut given = threads(vec![thread(&[(SONAR, 10)])]);
    given.threads[0].notes[0].username.clear();
    assert_eq!(ignoring(", @,", ADA, given.clone()), given);
}

#[test]
fn a_thread_an_ignored_user_started_goes_unless_someone_but_the_author_wrote() {
    let answered = thread(&[(SONAR, 10), (BOB, 20), (SONAR, 30)]);
    assert!(left(BOB, vec![thread(&[(SONAR, 10)]), answered]).is_empty());
    let reviewed = thread(&[(SONAR, 10), (BOB, 20), (ADA, 30)]);
    assert_eq!(left(BOB, vec![reviewed]), [thread(&[(BOB, 20), (ADA, 30)])]);
}

#[test]
fn a_thread_only_ignored_users_wrote_in_goes() {
    let given = threads(vec![thread(&[(SONAR, 10), (CAROL, 20)])]);
    let kept = ignoring("sonarqube, carol", BOB, given);
    assert!(kept.threads.is_empty());
}

#[test]
fn an_ignored_author_leaves_the_threads_others_wrote_in() {
    let started = thread(&[(BOB, 10), (ADA, 20), (BOB, 30)]);
    let answered = thread(&[(ADA, 15), (BOB, 25)]);
    let given = threads(vec![thread(&[(BOB, 5)]), started, answered]);
    assert_eq!(state(BOB, &given), ReviewState::ToRecheck);
    let kept = ignoring("bob", BOB, given);
    assert_eq!(kept.threads, [thread(&[(ADA, 20)]), thread(&[(ADA, 15)])]);
    assert_eq!(state(BOB, &kept), ReviewState::WaitingOnAuthor);
}

#[test]
fn an_ignored_user_leaves_the_threads_others_started() {
    let given = vec![thread(&[(BOB, 10), (SONAR, 20)]), thread(&[(CAROL, 15)])];
    let expected = [thread(&[(BOB, 10)]), thread(&[(CAROL, 15)])];
    assert_eq!(left(BOB, given), expected);
}

#[test]
fn the_users_own_comments_and_approval_are_never_ignored() {
    let given = Activity {
        approvers: vec![approver(ADA)],
        ..threads(vec![thread(&[(ADA, 10)])])
    };
    let kept = ignoring("ada", BOB, given.clone());
    assert_eq!(kept.threads, given.threads);
    assert_eq!(kept.ignored.approvers, BTreeSet::new());
    assert_eq!(state(BOB, &kept), ReviewState::ApprovedByYou);
}

#[test]
fn an_ignored_thread_counts_in_no_state_reminder_or_dot() {
    let given = threads(vec![thread(&[(SONAR, 10)])]);
    assert_eq!(state(ADA, &given), ReviewState::ThreadsToAddress(1));
    assert!(reminder(&request(ADA), &given, ADA).is_some());
    let kept = ignoring("sonarqube", ADA, given.clone());
    assert_eq!(state(ADA, &kept), ReviewState::WaitingForReview);
    assert_eq!(reminder(&request(ADA), &kept, ADA), None);
    assert_eq!(NoteTimes::of(&kept, ADA), NoteTimes::default());

    assert_eq!(state(BOB, &given), ReviewState::ReviewedByOthers);
    let kept = ignoring("sonarqube", BOB, given);
    assert_eq!(state(BOB, &kept), ReviewState::WaitingForReview);
}

fn approver(id: u64) -> Approver {
    Approver {
        id,
        name: format!("User {id}"),
        username: username(id),
        approved_at: None,
    }
}

#[test]
fn an_ignored_users_approval_shows_but_is_no_review() {
    let approval_note = ApprovalNote {
        user_id: SONAR,
        username: username(SONAR),
        created: 20,
        approved: true,
    };
    let given = Activity {
        approvers: vec![approver(SONAR)],
        approval_notes: vec![approval_note],
        ..Activity::default()
    };
    assert_eq!(state(BOB, &given), ReviewState::ReviewedByOthers);
    let kept = ignoring("sonarqube", BOB, given.clone());
    assert_eq!(state(BOB, &kept), ReviewState::WaitingForReview);
    let words = approvals::approval_text(&kept.approvers, ADA).unwrap();
    assert_eq!(words.tooltip, "Approved by User 4");
    // A push removed the approval: only its note is left.
    let removed = Activity {
        approvers: Vec::new(),
        ..given
    };
    let kept = ignoring("sonarqube", BOB, removed);
    assert_eq!(state(BOB, &kept), ReviewState::WaitingForReview);
}

/// The alerts of Ada's poll of her own merge request, with `names` ignored.
fn alerts(seen: &mut SeenState, names: &str, activity: Activity) -> Vec<AlertKind> {
    let polled = polled(ADA, activity).without_ignored(&IgnoredUsers::parse(names));
    seen.check(URL, &polled, &Reminding::default())
        .into_iter()
        .flat_map(|alert| alert.news)
        .collect()
}

#[test]
fn ignored_comments_never_alert_and_bring_no_old_toast_once_no_longer_ignored() {
    let mut seen = SeenState::default();
    assert!(alerts(&mut seen, "sonarqube", Activity::default()).is_empty());
    let given = threads(vec![thread(&[(SONAR, 10)])]);
    assert!(alerts(&mut seen, "sonarqube", given.clone()).is_empty());
    assert!(alerts(&mut seen, "", given).is_empty(), "no old toast");
    let newer = threads(vec![thread(&[(SONAR, 10), (SONAR, 20)])]);
    assert_eq!(alerts(&mut seen, "", newer), [AlertKind::Comments(2)]);
}

#[test]
fn a_comment_older_than_an_ignored_one_in_the_same_poll_alerts() {
    let mut seen = SeenState::default();
    alerts(&mut seen, "sonarqube", Activity::default());
    let given = threads(vec![thread(&[(BOB, 10)]), thread(&[(SONAR, 20)])]);
    let name = "User 2".to_owned();
    assert_eq!(
        alerts(&mut seen, "sonarqube", given),
        [AlertKind::Commented { name }]
    );
}

#[test]
fn what_a_new_projects_first_check_left_out_brings_no_toast_once_no_longer_ignored() {
    let mut seen = SeenState::default();
    let given = threads(vec![thread(&[(SONAR, 10)])]);
    assert!(alerts(&mut seen, "sonarqube", given.clone()).is_empty());
    assert!(alerts(&mut seen, "", given).is_empty());
}

#[test]
fn a_reply_in_a_thread_left_out_still_reads_everything_before_it() {
    let mut seen = SeenState::default();
    alerts(&mut seen, "sonarqube", Activity::default());
    let answered = thread(&[(SONAR, 5), (ADA, 20)]);
    let given = threads(vec![thread(&[(BOB, 10)]), answered]);
    assert!(alerts(&mut seen, "sonarqube", given.clone()).is_empty());
    let kept = ignoring("sonarqube", ADA, given);
    let times = NoteTimes {
        own: 20,
        others: 10,
    };
    assert_eq!(NoteTimes::of(&kept, ADA), times);
    assert_eq!(state(ADA, &kept), ReviewState::ThreadsToAddress(1));
}

#[test]
fn an_ignored_users_approval_still_alerts() {
    let mut seen = SeenState::default();
    alerts(&mut seen, "sonarqube", Activity::default());
    let given = Activity {
        approvers: vec![approver(SONAR)],
        ..Activity::default()
    };
    let name = "User 4".to_owned();
    assert_eq!(
        alerts(&mut seen, "sonarqube", given),
        [AlertKind::Approved { name }]
    );
}

fn answer(body: &str) -> HttpOutcome {
    HttpOutcome::Answer {
        status: 200,
        body: body.to_owned(),
        headers: Headers::default(),
    }
}

#[test]
fn usernames_are_read_from_gitlabs_answers() {
    let body = r#"[
      {"notes":[{"author":{"id":4,"name":"Sonar","username":"sonarqube"},
        "created_at":"2026-12-01T10:00:00Z","system":false}]},
      {"notes":[{"author":{"id":4,"username":"sonarqube"},"system":true,
        "created_at":"2026-12-01T10:00:00Z","body":"approved this merge request"}]}]"#;
    let read = Activity::new(discussions_answer(answer(body), URL).unwrap().items, vec![]);
    assert_eq!(read.threads[0].notes[0].username, "sonarqube");
    assert_eq!(read.approval_notes[0].username, "sonarqube");
    let body = r#"{"approved_by":[{"user":{"id":4,"name":"Sonar","username":"sonarqube"}}]}"#;
    let read = approvals::approvals_answer(answer(body), URL).unwrap();
    assert_eq!(read.approvers[0].username, "sonarqube");
}
