use super::*;
use crate::gitlab::approvals::ApprovalNote;
use crate::gitlab::merge_requests::Failure;
use crate::gitlab::merge_status::MergeStatus;
use crate::gitlab::pipelines::Pipeline;
use crate::gitlab::projects::Project;
use std::sync::Arc;

use crate::gitlab::reminder_hold::{ReminderChoice, ReminderHold};
use crate::gitlab::reminders::{
    ReminderDetail, ReminderHours, ReminderReason, ReminderState, poll_reminders,
};
use crate::gitlab::review_state::{NoteTimes, ReviewState, Thread};
use crate::gitlab::reviewers::Reviewer;

const URL: &str = "https://gitlab.example.com";
const ADA: u64 = 1;
const BOB: u64 = 2;
const CAROL: u64 = 3;
const APP: u64 = 10;
const LIB: u64 = 20;

fn project(id: u64) -> Project {
    Project {
        id,
        path: format!("group/p{id}"),
        folder: None,
    }
}

fn request(project_id: u64, iid: u64, author_id: u64, draft: bool) -> MergeRequest {
    MergeRequest {
        project_id,
        project_path: format!("group/p{project_id}"),
        iid,
        title: format!("MR {iid}"),
        web_url: String::new(),
        source_branch: String::new(),
        from_fork: false,
        author_id,
        author: format!("User {author_id}"),
        reviewers: Vec::new(),
        draft,
        created: 100,
        updated_at: String::new(),
        updated: 200,
        review: ReviewState::Unknown,
        approval: None,
        resolved_threads: None,
        reviewer_words: None,
        merge: None,
    }
}

/// Notes (author, time), one thread each.
fn activity(notes: &[(u64, i64)]) -> Activity {
    let threads = notes
        .iter()
        .map(|&(author_id, created)| Thread {
            notes: vec![Note {
                author_id,
                author: format!("User {author_id}"),
                created,
                ..Note::default()
            }],
            ..Thread::default()
        })
        .collect();
    Activity {
        threads,
        ..Activity::default()
    }
}

/// The merge checks of a merge request without a pipeline, on GitLab before 15.6.
fn no_pipeline() -> MergeChecks {
    MergeChecks {
        pipeline: None,
        status: MergeStatus::new(None, false, None),
    }
}

/// A poll for Ada of project `APP` listing `requests`, with the activities read; hers have no
/// pipeline (the others' is never read).
fn polled(requests: Vec<MergeRequest>, reviews: Vec<(Key, Activity)>) -> Polled {
    let checks = requests
        .iter()
        .filter(|request| request.author_id == ADA)
        .map(|request| ((request.project_id, request.iid), Ok(no_pipeline())))
        .collect();
    Polled {
        checks,
        user_id: ADA,
        projects: vec![(project(APP), Ok(requests))],
        reviews: reviews
            .into_iter()
            .map(|(key, activity)| (key, Ok(activity)))
            .collect(),
    }
}

fn check(state: &mut SeenState, polled: &Polled) -> Vec<AlertKind> {
    state
        .check(URL, polled, &Reminding::default())
        .into_iter()
        .flat_map(|alert| alert.news)
        .collect()
}

/// A state that knows project `APP` with `requests` (a first, silent poll).
fn known(requests: Vec<MergeRequest>, reviews: Vec<(Key, Activity)>) -> SeenState {
    let mut state = SeenState::default();
    assert!(check(&mut state, &polled(requests, reviews)).is_empty());
    state
}

fn opened(author_id: u64) -> AlertKind {
    AlertKind::Opened {
        author: format!("User {author_id}"),
    }
}

#[test]
fn a_project_seen_for_the_first_time_is_recorded_without_alerts() {
    let mut state = SeenState::default();
    let requests = vec![request(APP, 1, BOB, false), request(APP, 2, ADA, false)];
    let reviews = vec![((APP, 2), activity(&[(BOB, 900)]))];
    assert!(check(&mut state, &polled(requests, reviews)).is_empty());
    let mine = state.seen(URL, (APP, 2)).unwrap();
    assert_eq!(
        (mine.alerted, mine.read),
        (900, 900),
        "the newest note is the mark"
    );
    let others = state.seen(URL, (APP, 1)).unwrap();
    assert_eq!(
        (others.alerted, others.read),
        (200, 200),
        "else the update time"
    );
    // Another instance URL starts from nothing too.
    let polled = polled(vec![request(APP, 3, BOB, false)], Vec::new());
    assert!(
        state
            .check("https://other.example.com", &polled, &Reminding::default())
            .is_empty()
    );
}

#[test]
fn someone_else_opening_a_merge_request_alerts_but_not_the_user_or_a_draft() {
    let mut state = known(Vec::new(), Vec::new());
    let requests = vec![
        request(APP, 1, BOB, false),
        request(APP, 2, ADA, false),
        request(APP, 3, CAROL, true),
    ];
    assert_eq!(
        check(&mut state, &polled(requests.clone(), Vec::new())),
        [opened(BOB)]
    );
    assert!(
        check(&mut state, &polled(requests, Vec::new())).is_empty(),
        "once"
    );
}

#[test]
fn a_draft_by_someone_else_moving_out_of_draft_alerts_once() {
    let mut state = known(
        vec![request(APP, 1, BOB, true), request(APP, 2, ADA, true)],
        Vec::new(),
    );
    let ready = vec![request(APP, 1, BOB, false), request(APP, 2, ADA, false)];
    assert_eq!(
        check(&mut state, &polled(ready.clone(), Vec::new())),
        [AlertKind::ReadyForReview],
        "the user's own merge request leaving Draft doesn't alert"
    );
    assert!(check(&mut state, &polled(ready, Vec::new())).is_empty());
}

#[test]
fn a_comment_on_the_users_merge_request_alerts_counting_all_unread() {
    let mine = request(APP, 1, ADA, true);
    let mut state = known(vec![mine.clone()], vec![((APP, 1), activity(&[]))]);
    let poll = |notes: &[(u64, i64)]| polled(vec![mine.clone()], vec![((APP, 1), activity(notes))]);
    let one = [(BOB, 300)];
    assert_eq!(
        check(&mut state, &poll(&one)),
        [AlertKind::Commented {
            name: "User 2".to_owned()
        }],
        "a Draft of the user's alerts too"
    );
    assert!(check(&mut state, &poll(&one)).is_empty(), "alerted once");
    let three = [(BOB, 300), (CAROL, 400), (BOB, 500)];
    assert_eq!(check(&mut state, &poll(&three)), [AlertKind::Comments(3)]);
    let seen = state.seen(URL, (APP, 1)).unwrap();
    assert_eq!((seen.alerted, seen.read), (500, 200));
}

#[test]
fn a_note_by_the_user_reads_everything_before_it_and_never_alerts() {
    let mine = request(APP, 1, ADA, false);
    let mut state = known(vec![mine.clone()], Vec::new());
    let poll = |notes: &[(u64, i64)]| polled(vec![mine.clone()], vec![((APP, 1), activity(notes))]);
    assert!(check(&mut state, &poll(&[(BOB, 300), (ADA, 400)])).is_empty());
    assert_eq!(state.seen(URL, (APP, 1)).unwrap().read, 400);
    assert_eq!(
        check(&mut state, &poll(&[(BOB, 300), (ADA, 400), (CAROL, 500)])),
        [AlertKind::Commented {
            name: "User 3".to_owned()
        }],
        "only the comment after the user's counts"
    );
}

#[test]
fn comments_on_someone_elses_merge_request_never_alert() {
    let theirs = request(APP, 1, BOB, false);
    let mut state = known(vec![theirs.clone()], Vec::new());
    let reviews = vec![((APP, 1), activity(&[(CAROL, 300)]))];
    assert!(check(&mut state, &polled(vec![theirs], reviews)).is_empty());
}

#[test]
fn opening_a_merge_request_marks_it_read_so_only_later_comments_count() {
    let mine = request(APP, 1, ADA, false);
    let mut state = known(vec![mine.clone()], Vec::new());
    let poll = |notes: &[(u64, i64)]| polled(vec![mine.clone()], vec![((APP, 1), activity(notes))]);
    assert_eq!(check(&mut state, &poll(&[(BOB, 300)])).len(), 1);
    assert!(state.mark_read(URL, (APP, 1), 350));
    assert!(!state.mark_read(URL, (APP, 1), 350), "no move, no change");
    assert!(!state.mark_read(URL, (APP, 9), 350), "not known");
    assert_eq!(
        check(&mut state, &poll(&[(BOB, 300), (BOB, 400), (CAROL, 450)])),
        [AlertKind::Comments(2)]
    );
}

#[test]
fn closed_merge_requests_go_and_failed_or_unpolled_lists_stay_until_unsubscribed() {
    let mut state = known(vec![request(APP, 1, BOB, false)], Vec::new());
    let lib = Polled {
        user_id: ADA,
        projects: vec![
            (project(APP), Err(Failure::Failed("down".to_owned()))),
            (project(LIB), Ok(vec![request(LIB, 5, BOB, false)])),
        ],
        reviews: Vec::new(),
        checks: Vec::new(),
    };
    assert!(
        check(&mut state, &lib).is_empty(),
        "a new project is silent"
    );
    assert!(
        state.seen(URL, (APP, 1)).is_some(),
        "a failed list keeps its entries"
    );
    assert!(check(&mut state, &polled(Vec::new(), Vec::new())).is_empty());
    assert!(state.seen(URL, (APP, 1)).is_none(), "merged or closed");
    state.check(URL, &polled(Vec::new(), Vec::new()), &Reminding::default());
    assert!(
        state.seen(URL, (LIB, 5)).is_some(),
        "polled by another app instance only"
    );
    assert!(state.forget_projects(URL, &[LIB]));
    assert!(state.seen(URL, (LIB, 5)).is_none(), "unsubscribed");
    assert!(!state.forget_projects(URL, &[LIB]), "already gone");
}

#[test]
fn what_changed_while_offline_alerts_at_the_next_poll() {
    let mut state = known(Vec::new(), Vec::new());
    let requests: Vec<MergeRequest> = (1..=5).map(|iid| request(APP, iid, BOB, false)).collect();
    assert_eq!(check(&mut state, &polled(requests, Vec::new())).len(), 5);
}

#[test]
fn alert_texts_name_the_project_and_iid() {
    let alert = |kind| Alert {
        key: (APP, 12),
        title: "Fix".to_owned(),
        project_path: "group/app".to_owned(),
        news: vec![kind],
    };
    assert_eq!(
        alert(opened(BOB)).text(),
        "group/app !12 · Opened by User 2"
    );
    assert_eq!(
        alert(AlertKind::ReadyForReview).text(),
        "group/app !12 · Ready for review, out of Draft"
    );
    let commented = AlertKind::Commented {
        name: "Bob".to_owned(),
    };
    assert_eq!(alert(commented).text(), "group/app !12 · Bob commented");
    assert_eq!(
        alert(AlertKind::Comments(4)).text(),
        "group/app !12 · 4 new comments"
    );
    let approved = AlertKind::Approved {
        name: "Bob".to_owned(),
    };
    let mut both = alert(approved);
    both.news.push(AlertKind::NoOpenThreads);
    assert_eq!(
        both.text(),
        "group/app !12 · Approved by Bob · No open threads"
    );
    assert_eq!(
        alert(AlertKind::Approvals(2)).text(),
        "group/app !12 · Approved by 2"
    );
    assert_eq!(
        alert(AlertKind::ToRecheck).text(),
        "group/app !12 · To re-check"
    );
    let news = vec![alert(opened(BOB)); 5];
    assert_eq!(summary_text(&news), "5 merge requests have news");
    let mut both = news.clone();
    both.push(alert(AlertKind::Reminder(
        "Reminder: no review yet".to_owned(),
    )));
    assert_eq!(
        summary_text(&both),
        "6 merge requests have news or reminders"
    );
    assert_eq!(
        alert(AlertKind::Reminder("Reminder: no review yet".to_owned())).text(),
        "group/app !12 · Reminder: no review yet"
    );
}

/// Whether `request` is new for Ada with `notes` (author, time) read, or none read.
fn is_new(state: &SeenState, request: &MergeRequest, notes: Option<&[(u64, i64)]>) -> bool {
    let notes = notes.map(|notes| NoteTimes::of(&activity(notes), ADA));
    state.is_new(URL, request, notes)
}

#[test]
fn nothing_is_new_at_a_projects_first_sight() {
    let mut fresh = request(APP, 1, BOB, false);
    fresh.updated = fresh.created;
    let requests = vec![fresh.clone(), request(APP, 2, ADA, false)];
    let reviews = vec![((APP, 2), activity(&[(BOB, 150)]))];
    let state = known(requests.clone(), reviews);
    assert!(!is_new(&state, &fresh, None), "updated when created");
    assert!(!is_new(&state, &requests[1], Some(&[(BOB, 150)])));
    let unknown = request(LIB, 1, BOB, false);
    assert!(!is_new(&state, &unknown, None), "no baseline yet");
}

#[test]
fn someone_elses_merge_request_is_new_until_opened_but_not_the_users() {
    let mut state = known(Vec::new(), Vec::new());
    let mut theirs = request(APP, 1, BOB, false);
    theirs.updated = theirs.created;
    let mine = request(APP, 2, ADA, false);
    check(
        &mut state,
        &polled(vec![theirs.clone(), mine.clone()], Vec::new()),
    );
    assert!(is_new(&state, &theirs, None));
    assert!(!is_new(&state, &mine, None), "the user opened it");
    assert!(
        state.mark_read(URL, (APP, 1), theirs.updated),
        "opened, though the read mark stays at its creation"
    );
    assert!(!is_new(&state, &theirs, None));
}

#[test]
fn a_hidden_draft_leaving_draft_is_new_until_opened() {
    let mut state = known(Vec::new(), Vec::new());
    let draft = request(APP, 1, BOB, true);
    check(&mut state, &polled(vec![draft], Vec::new()));
    let ready = request(APP, 1, BOB, false);
    check(&mut state, &polled(vec![ready.clone()], Vec::new()));
    assert!(is_new(&state, &ready, None));
}

#[test]
fn a_note_by_someone_else_after_the_read_mark_is_new() {
    let theirs = request(APP, 1, BOB, false);
    let state = known(vec![theirs.clone()], Vec::new());
    // Read up to its update time, 200.
    assert!(!is_new(&state, &theirs, Some(&[(BOB, 200)])), "at the mark");
    assert!(
        is_new(&state, &theirs, Some(&[(BOB, 201)])),
        "the author replied"
    );
    assert!(is_new(&state, &theirs, Some(&[(CAROL, 300)])));
    assert!(
        !is_new(&state, &theirs, Some(&[(CAROL, 300), (ADA, 300)])),
        "the user's note reads everything before it"
    );
    assert!(
        !is_new(&state, &theirs, Some(&[(ADA, 400)])),
        "only own notes"
    );
}

#[test]
fn a_note_by_the_user_opens_a_new_merge_request() {
    let mut state = known(Vec::new(), Vec::new());
    let theirs = request(APP, 1, BOB, false);
    check(&mut state, &polled(vec![theirs.clone()], Vec::new()));
    assert!(is_new(&state, &theirs, Some(&[])), "no note yet");
    assert!(!is_new(&state, &theirs, Some(&[(ADA, 150)])));
    assert!(is_new(&state, &theirs, Some(&[(ADA, 150), (BOB, 160)])));
}

#[test]
fn new_keys_are_the_merge_requests_with_something_new() {
    let mine = request(APP, 1, ADA, false);
    let mut state = known(vec![mine.clone()], Vec::new());
    let theirs = request(APP, 2, BOB, false);
    let listed = vec![mine.clone(), theirs.clone()];
    check(&mut state, &polled(listed.clone(), Vec::new()));
    let commented = NoteTimes::of(&activity(&[(BOB, 300), (CAROL, 400)]), ADA);
    let notes = |key: Key| (key == (APP, 1)).then_some(commented);
    let new = |state: &SeenState| -> Vec<Key> {
        state.new_keys(URL, &listed, notes).into_iter().collect()
    };
    assert_eq!(new(&state), [(APP, 1), (APP, 2)], "one each, not per note");
    state.mark_read(URL, (APP, 2), 200);
    assert_eq!(new(&state), [(APP, 1)]);
    state.mark_read(URL, (APP, 1), 400);
    assert_eq!(new(&state), Vec::<Key>::new());
    assert_eq!(new_count_text(1), "1 merge request with something new");
    assert_eq!(new_count_text(3), "3 merge requests with something new");
}

#[test]
fn each_change_of_the_file_gives_a_newer_snapshot() {
    let dir = temp_dir("snapshot");
    let file = SeenFile::new(dir.join("merge_requests.json"));
    let theirs = request(APP, 1, BOB, false);
    let first = file
        .check(URL, &polled(Vec::new(), Vec::new()), &Reminding::default())
        .snapshot;
    let second = file.check(
        URL,
        &polled(vec![theirs.clone()], Vec::new()),
        &Reminding::default(),
    );
    let (first, second) = (first.unwrap(), second.snapshot.unwrap());
    assert!(second.version > first.version);
    assert!(second.state.is_new(URL, &theirs, None));
    let read = file.mark_read(URL, (APP, 1), 200);
    assert!(read.result);
    let read = read.snapshot.unwrap();
    assert!(read.version > second.version && !read.state.is_new(URL, &theirs, None));
    assert_eq!(read.state, file.load().unwrap(), "the state written");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_file_from_before_the_count_reads_as_opened() {
    let text =
        r#"{"instances":{"u":{"projects":{"10":{"1":{"draft":false,"alerted":5,"read":5}}}}}}"#;
    let state: SeenState = serde_json::from_str(text).unwrap();
    let seen = state.seen("u", (APP, 1)).unwrap();
    assert!(!seen.unopened && seen.reminded == 0 && !seen.reminder_unseen);
}

#[test]
fn a_worktree_stays_recorded_once_its_merge_request_closed_or_its_project_is_unsubscribed() {
    let dir = temp_dir("worktrees");
    let file = SeenFile::new(dir.join("merge_requests.json"));
    let record =
        |iid: u64, path: &str| WorktreeRecord::new((APP, iid), "/dev/app".into(), path.into());
    let first = record(1, "/dev/app-worktrees/mr-1");
    assert!(file.record_worktree(URL, first.clone()).result);
    assert!(!file.record_worktree(URL, first.clone()).result, "once");
    let listed = polled(vec![request(APP, 1, BOB, false)], Vec::new());
    file.check(URL, &listed, &Reminding::default());
    file.check(URL, &polled(Vec::new(), Vec::new()), &Reminding::default());
    file.forget_projects(URL, &[APP]);
    let state = file.load().unwrap();
    assert!(state.seen(URL, (APP, 1)).is_none(), "closed");
    assert_eq!(state.worktrees(URL), std::slice::from_ref(&first));
    assert!(state.worktrees("https://other.example.com").is_empty());

    // Another one, then one made again at the first's path.
    let second = record(2, "/dev/app-worktrees/mr-2");
    let again = record(3, "/dev/app-worktrees/mr-1");
    file.record_worktree(URL, second.clone());
    file.record_worktree(URL, again.clone());
    assert_eq!(file.load().unwrap().worktrees(URL), [second, again]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_closed_merge_requests_worktree_is_remembered_until_it_is_listed_again_or_gone() {
    let mut state = SeenState::default();
    let record = |iid: u64| {
        let path = format!("/dev/app-worktrees/mr-{iid}");
        WorktreeRecord::new((APP, iid), "/dev/app".into(), path.into())
    };
    state.record_worktree(URL, record(1));
    state.record_worktree(URL, record(2));
    let keys = BTreeSet::from([(APP, 1), (LIB, 2)]);
    assert!(state.mark_closed(URL, &keys));
    assert!(!state.mark_closed(URL, &keys), "once");
    let closed = |state: &SeenState| -> Vec<bool> {
        let worktrees = state.worktrees(URL).iter();
        worktrees.map(|record| record.closed).collect()
    };
    assert_eq!(closed(&state), [true, false]);
    let text = serde_json::to_string(&state).unwrap();
    assert_eq!(serde_json::from_str::<SeenState>(&text).unwrap(), state);

    // Told once, whatever is known of it since it was read.
    assert!(state.tell_kept(URL, &record(1)));
    assert!(!state.tell_kept(URL, &record(1)));
    assert!(!state.tell_kept(URL, &record(3)), "not recorded");

    let other = polled(vec![request(APP, 2, BOB, false)], Vec::new());
    state.check(URL, &other, &Reminding::default());
    assert_eq!(closed(&state), [true, false], "not listed");
    let reopened = polled(vec![request(APP, 1, BOB, false)], Vec::new());
    state.check(URL, &reopened, &Reminding::default());
    assert_eq!(closed(&state), [false, false]);
    assert!(!state.tell_kept(URL, &record(1)), "told already");

    assert!(state.forget_worktree(URL, &record(1)));
    assert!(!state.forget_worktree(URL, &record(1)));
    assert_eq!(state.worktrees(URL), [record(2)]);
}

#[test]
fn a_malformed_worktree_record_doesnt_lose_the_others() {
    let good = r#"{"project_id": 10, "iid": 2, "main": "/dev/app", "path": "/dev/mr-2"}"#;
    let text = format!(
        r#"{{"instances": {{"{URL}": {{"worktrees": [{{"iid": "one"}}, {good}, null]}}}}}}"#
    );
    let state: SeenState = serde_json::from_str(&text).unwrap();
    let iids: Vec<_> = state.worktrees(URL).iter().map(|known| known.iid).collect();
    assert_eq!(iids, [2]);
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("agentws-seen-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

#[test]
fn the_file_is_read_before_each_change_and_written_when_it_changed() {
    let dir = temp_dir("file");
    let path = dir.join("merge_requests.json");
    let file = SeenFile::new(path.clone());
    let first = polled(vec![request(APP, 1, BOB, true)], Vec::new());
    let changed = file.check(URL, &first, &Reminding::default());
    assert!(changed.result.is_empty() && changed.written.is_ok());
    assert!(file.load().unwrap().seen(URL, (APP, 1)).unwrap().draft);
    // Another instance recorded the merge request out of Draft (and alerted it).
    let mut other = file.load().unwrap();
    other.check(
        URL,
        &polled(vec![request(APP, 1, BOB, false)], Vec::new()),
        &Reminding::default(),
    );
    fs::write(&path, serde_json::to_string(&other).unwrap()).unwrap();
    let ready = polled(vec![request(APP, 1, BOB, false)], Vec::new());
    assert!(
        file.check(URL, &ready, &Reminding::default())
            .result
            .is_empty(),
        "taken by the other instance"
    );
    file.mark_read(URL, (APP, 1), 700).written.unwrap();
    assert_eq!(file.load().unwrap().seen(URL, (APP, 1)).unwrap().read, 700);
    // A broken file is nothing seen: the project is recorded again, silently.
    fs::write(&path, "{not json").unwrap();
    assert!(
        file.check(URL, &ready, &Reminding::default())
            .result
            .is_empty()
    );
    assert!(file.load().unwrap().seen(URL, (APP, 1)).is_some());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_read_error_other_than_a_missing_file_changes_nothing() {
    let dir = temp_dir("unreadable");
    let path = dir.join("merge_requests.json");
    // A directory where the file should be: reading it fails, but not with NotFound.
    fs::create_dir_all(&path).unwrap();
    let file = SeenFile::new(path.clone());
    assert!(file.load().is_err());
    let first = polled(vec![request(APP, 1, BOB, true)], Vec::new());
    let changed = file.check(URL, &first, &Reminding::default());
    assert!(changed.result.is_empty() && changed.written.is_err());
    assert!(changed.snapshot.is_none(), "nothing read, no state");
    assert!(file.mark_read(URL, (APP, 1), 700).written.is_err());
    assert!(path.is_dir(), "the unreadable path is left alone");
    let _ = fs::remove_dir_all(&dir);
    assert!(
        file.load().unwrap() == SeenState::default(),
        "a missing file is nothing seen"
    );
}

const DAY: i64 = 24 * 3600;

/// A day's delays, at `now`, with merge request `key` reminding since 200 (no review yet).
fn reminding(now: i64, keys: &[Key]) -> Reminding {
    reminding_since(now, 200, keys)
}

fn reminding_since(now: i64, since: i64, keys: &[Key]) -> Reminding {
    let reminder = Arc::new(Reminder {
        state: ReminderState {
            reason: ReminderReason::NoReviewYet,
            since,
        },
        detail: ReminderDetail::NoReviewYet,
    });
    Reminding {
        scope: NotifyScope::Subscribed,
        delays: Some(ReminderDelays {
            after: ReminderHours::new(24.),
            again: ReminderHours::new(24.),
        }),
        now,
        reminders: keys.iter().map(|&key| (key, reminder.clone())).collect(),
    }
}

fn remind(state: &mut SeenState, polled: &Polled, reminding: &Reminding) -> Vec<AlertKind> {
    state
        .check(URL, polled, reminding)
        .into_iter()
        .flat_map(|alert| alert.news)
        .collect()
}

fn reminder_text(days: i64) -> AlertKind {
    AlertKind::Reminder(format!("Reminder: no review yet, ready for {days} d"))
}

#[test]
fn a_due_reminder_comes_once_then_again_after_the_repeat_delay() {
    let theirs = vec![request(APP, 1, BOB, false)];
    let mut state = known(theirs.clone(), Vec::new());
    let poll = polled(theirs, Vec::new());
    let at = |now| reminding(now, &[(APP, 1)]);
    assert!(
        remind(&mut state, &poll, &at(200 + DAY - 1)).is_empty(),
        "not yet"
    );
    assert_eq!(
        remind(&mut state, &poll, &at(200 + DAY)),
        [reminder_text(1)]
    );
    assert!(
        remind(&mut state, &poll, &at(200 + DAY + 60)).is_empty(),
        "given"
    );
    assert!(remind(&mut state, &poll, &at(200 + 2 * DAY - 1)).is_empty());
    assert_eq!(
        remind(&mut state, &poll, &at(200 + 2 * DAY)),
        [reminder_text(2)]
    );
    assert_eq!(state.seen(URL, (APP, 1)).unwrap().reminded, 200 + 2 * DAY);
}

#[test]
fn a_new_state_waits_its_own_first_delay_whatever_the_local_clock_says() {
    let theirs = vec![request(APP, 1, BOB, false)];
    let mut state = known(theirs.clone(), Vec::new());
    let poll = polled(theirs, Vec::new());
    assert_eq!(
        remind(&mut state, &poll, &reminding(200 + DAY, &[(APP, 1)])),
        [reminder_text(1)]
    );
    // A new state that began (GitLab time) before the local time of the last reminder, as
    // with a local clock running ahead: it is due after its own delay, not the repeat one.
    let since = 200 + DAY - 100;
    let now = since + DAY;
    assert_eq!(
        remind(&mut state, &poll, &reminding_since(now, since, &[(APP, 1)])),
        [reminder_text(1)]
    );
    let seen = state.seen(URL, (APP, 1)).unwrap();
    assert_eq!((seen.reminded, seen.reminded_since), (now, since));
}

#[test]
fn nothing_reminds_while_reminders_are_off() {
    let theirs = vec![request(APP, 1, BOB, false)];
    let mut state = known(theirs.clone(), Vec::new());
    let off = Reminding {
        delays: None,
        ..reminding(200 + 9 * DAY, &[(APP, 1)])
    };
    assert!(remind(&mut state, &polled(theirs, Vec::new()), &off).is_empty());
    assert_eq!(state.seen(URL, (APP, 1)).unwrap().reminded, 0);
}

#[test]
fn an_alert_beats_a_reminder_that_still_counts_as_given() {
    let mut state = known(Vec::new(), Vec::new());
    let poll = polled(vec![request(APP, 1, BOB, false)], Vec::new());
    let now = 200 + 3 * DAY;
    assert_eq!(
        remind(&mut state, &poll, &reminding(now, &[(APP, 1)])),
        [opened(BOB)]
    );
    let seen = state.seen(URL, (APP, 1)).unwrap();
    assert!(seen.reminded == now && seen.reminder_unseen);
}

#[test]
fn a_project_seen_for_the_first_time_reminds_of_what_is_stuck() {
    let mut state = SeenState::default();
    let poll = polled(vec![request(APP, 1, BOB, false)], Vec::new());
    assert_eq!(
        remind(&mut state, &poll, &reminding(200 + DAY, &[(APP, 1)])),
        [reminder_text(1)],
        "no alert, but the reminder"
    );
}

#[test]
fn a_reminder_given_for_an_earlier_state_shows_no_clock() {
    let theirs = vec![request(APP, 1, BOB, false)];
    let mut state = known(theirs.clone(), Vec::new());
    let poll = polled(theirs.clone(), Vec::new());
    remind(&mut state, &poll, &reminding(200 + DAY, &[(APP, 1)]));
    assert_eq!(clocks(&state, &theirs), [(APP, 1)], "given for this state");
    let later = Reminder {
        state: ReminderState {
            reason: ReminderReason::NoReviewYet,
            since: 200 + DAY + 1,
        },
        detail: ReminderDetail::NoReviewYet,
    };
    assert!(
        state
            .reminder_keys(URL, &theirs, |_| Some(&later))
            .is_empty()
    );
}

/// The keys of `requests` with a reminder Ada hasn't seen, all reminding since 200.
fn clocks(state: &SeenState, requests: &[MergeRequest]) -> Vec<Key> {
    let reminders = reminding(0, &[(APP, 1)]).reminders;
    let reminder = |key| reminders.get(&key).map(|reminder| &**reminder);
    state
        .reminder_keys(URL, requests, reminder)
        .into_iter()
        .collect()
}

#[test]
fn a_reminder_shows_until_opened_or_marked_read_and_comes_back_at_the_repeat() {
    let theirs = vec![request(APP, 1, BOB, false)];
    let mut state = known(theirs.clone(), Vec::new());
    let poll = polled(theirs.clone(), Vec::new());
    assert!(clocks(&state, &theirs).is_empty(), "none given yet");
    remind(&mut state, &poll, &reminding(200 + DAY, &[(APP, 1)]));
    assert_eq!(clocks(&state, &theirs), [(APP, 1)]);
    assert!(
        state.mark_read(URL, (APP, 1), 200),
        "a reminder seen is a change"
    );
    assert!(clocks(&state, &theirs).is_empty(), "seen");
    remind(&mut state, &poll, &reminding(200 + 2 * DAY, &[(APP, 1)]));
    assert_eq!(clocks(&state, &theirs), [(APP, 1)], "the repeat");
    let no_reminder = |_| None;
    assert!(
        state.reminder_keys(URL, &theirs, no_reminder).is_empty(),
        "the reason ended"
    );
}

#[test]
fn turning_draft_drops_a_reminder_and_drafts_never_remind() {
    let theirs = vec![request(APP, 1, BOB, false)];
    let mut state = known(theirs.clone(), Vec::new());
    remind(
        &mut state,
        &polled(theirs, Vec::new()),
        &reminding(200 + DAY, &[(APP, 1)]),
    );
    let draft = vec![request(APP, 1, BOB, true)];
    let later = reminding(200 + 5 * DAY, &[(APP, 1)]);
    assert!(remind(&mut state, &polled(draft.clone(), Vec::new()), &later).is_empty());
    assert!(!state.seen(URL, (APP, 1)).unwrap().reminder_unseen);
    assert!(clocks(&state, &draft).is_empty());
}

fn choose(state: &mut SeenState, choice: ReminderChoice) -> bool {
    state.choose_reminders(URL, (APP, 1), choice)
}

fn no_review_since(since: i64) -> ReminderState {
    ReminderState {
        reason: ReminderReason::NoReviewYet,
        since,
    }
}

/// Merge request !1 by Bob in a known project, reminded once at a day past 200.
fn reminded_once() -> (SeenState, Polled, Vec<MergeRequest>) {
    let theirs = vec![request(APP, 1, BOB, false)];
    let mut state = known(theirs.clone(), Vec::new());
    let poll = polled(theirs.clone(), Vec::new());
    assert_eq!(
        remind(&mut state, &poll, &reminding(200 + DAY, &[(APP, 1)])),
        [reminder_text(1)]
    );
    (state, poll, theirs)
}

fn hold(state: &SeenState, theirs: &[MergeRequest], since: i64) -> Option<ReminderHold> {
    let reminder = Reminder {
        state: no_review_since(since),
        detail: ReminderDetail::NoReviewYet,
    };
    state.reminder_hold(URL, &theirs[0], Some(&reminder))
}

#[test]
fn a_snooze_hides_the_clock_at_once_then_reminds_afresh_once_it_ends() {
    let (mut state, poll, theirs) = reminded_once();
    assert_eq!(hold(&state, &theirs, 200), Some(ReminderHold::Active));
    let until = 200 + 3 * DAY;
    let snooze = ReminderChoice::Snooze {
        state: no_review_since(200),
        until,
    };
    assert!(choose(&mut state, snooze));
    assert!(clocks(&state, &theirs).is_empty(), "the clock goes at once");
    assert_eq!(
        hold(&state, &theirs, 200),
        Some(ReminderHold::Snoozed { until })
    );
    let at = |now| reminding(now, &[(APP, 1)]);
    let due_repeat = remind(&mut state, &poll, &at(200 + 2 * DAY));
    assert!(due_repeat.is_empty(), "the repeat is due, but snoozed");
    assert!(
        remind(&mut state, &poll, &at(until - 1)).is_empty(),
        "snoozed"
    );
    assert_eq!(
        remind(&mut state, &poll, &at(until)),
        [reminder_text(3)],
        "fresh"
    );
    let seen = state.seen(URL, (APP, 1)).unwrap();
    assert_eq!(
        (seen.snooze, seen.reminded),
        (None, until),
        "repeats count from then"
    );
    assert_eq!(clocks(&state, &theirs), [(APP, 1)]);
    assert!(remind(&mut state, &poll, &at(until + DAY - 1)).is_empty());
    assert_eq!(
        remind(&mut state, &poll, &at(until + DAY)),
        [reminder_text(4)]
    );
}

#[test]
fn a_new_state_forgets_a_snooze_or_a_stop_and_waits_its_own_delay() {
    for choice in [
        ReminderChoice::Stop(no_review_since(200)),
        ReminderChoice::Snooze {
            state: no_review_since(200),
            until: 200 + 30 * DAY,
        },
    ] {
        let (mut state, poll, theirs) = reminded_once();
        choose(&mut state, choice);
        let since = 200 + 2 * DAY;
        assert!(
            remind(
                &mut state,
                &poll,
                &reminding_since(since + DAY - 1, since, &[(APP, 1)])
            )
            .is_empty()
        );
        let seen = state.seen(URL, (APP, 1)).unwrap();
        assert_eq!((seen.snooze, seen.stop), (None, None), "forgotten");
        assert_eq!(hold(&state, &theirs, since), None, "not reminded yet");
        assert_eq!(
            remind(
                &mut state,
                &poll,
                &reminding_since(since + DAY, since, &[(APP, 1)])
            ),
            [reminder_text(1)]
        );
    }
}

#[test]
fn a_stop_holds_until_the_state_changes_and_resuming_follows_the_usual_timing() {
    let (mut state, poll, theirs) = reminded_once();
    assert!(choose(
        &mut state,
        ReminderChoice::Stop(no_review_since(200))
    ));
    assert!(
        !choose(&mut state, ReminderChoice::Stop(no_review_since(200))),
        "no change"
    );
    assert!(clocks(&state, &theirs).is_empty());
    assert_eq!(hold(&state, &theirs, 200), Some(ReminderHold::Stopped));
    let at = |now| reminding(now, &[(APP, 1)]);
    assert!(
        remind(&mut state, &poll, &at(200 + 9 * DAY)).is_empty(),
        "stopped"
    );
    assert!(choose(&mut state, ReminderChoice::Resume));
    assert_eq!(hold(&state, &theirs, 200), Some(ReminderHold::Active));
    assert_eq!(
        remind(&mut state, &poll, &at(200 + 9 * DAY)),
        [reminder_text(9)],
        "the repeat was due long ago"
    );
}

#[test]
fn reminder_holds_are_offered_only_on_a_state_reminded_at_least_once() {
    let theirs = vec![request(APP, 1, BOB, false)];
    let state = known(theirs.clone(), Vec::new());
    assert_eq!(hold(&state, &theirs, 200), None, "never reminded");
    let (state, _, theirs) = reminded_once();
    assert_eq!(
        hold(&state, &theirs, 201),
        None,
        "reminded for another state"
    );
    let holds = state.reminder_holds(URL, &theirs, |_| None);
    assert!(holds.is_empty(), "no reminder now");
    let draft = vec![request(APP, 1, BOB, true)];
    assert_eq!(hold(&state, &draft, 200), None, "a Draft");
}

#[test]
fn a_snooze_is_kept_in_the_file_and_a_file_without_one_reads() {
    let (mut state, _, _) = reminded_once();
    let snooze = ReminderChoice::Snooze {
        state: no_review_since(200),
        until: 9,
    };
    choose(&mut state, snooze);
    let text = serde_json::to_string(&state).unwrap();
    assert!(text.contains(r#""snooze":{"reason":"no_review_yet","since":200,"until":9}"#));
    let read: SeenState = serde_json::from_str(&text).unwrap();
    assert_eq!(read, state);
    let seen: Seen = serde_json::from_str("{}").unwrap();
    assert_eq!((seen.snooze, seen.stop), (None, None));
}

#[test]
fn a_hold_with_an_unknown_reason_reads_as_none_and_keeps_the_rest() {
    let json = concat!(
        r#"{"reminded":5,"snooze":{"reason":"later","since":1,"until":2},"#,
        r#""stop":{"reason":"x","since":1}}"#
    );
    let seen: Seen = serde_json::from_str(json).unwrap();
    assert_eq!(seen.reminded, 5);
    assert_eq!((seen.snooze, seen.stop), (None, None));
}

/// Merge request !1's thread started by Bob at 150: open, or resolved at a time by someone.
fn bobs_thread(resolved: Option<(i64, Option<u64>)>) -> Thread {
    Thread {
        resolvable: true,
        resolved: resolved.is_some(),
        resolved_at: resolved.map(|(at, _)| at),
        resolved_by: resolved.and_then(|(_, by)| by),
        ..activity(&[(BOB, 150)]).threads.remove(0)
    }
}

fn threads(threads: Vec<Thread>) -> Activity {
    Activity {
        threads,
        ..Activity::default()
    }
}

/// `activity` with these users' approvals.
fn approved(activity: Activity, users: &[u64]) -> Activity {
    let approver = |&id: &u64| Approver {
        id,
        name: format!("User {id}"),
        ..Approver::default()
    };
    Activity {
        approvers: users.iter().map(approver).collect(),
        ..activity
    }
}

/// Notes (author, time) in one thread, and the pushes.
fn discussed(notes: &[(u64, i64)], pushes: &[i64]) -> Activity {
    let notes = activity(notes).notes().cloned().collect();
    Activity {
        threads: vec![Thread {
            notes,
            ..Thread::default()
        }],
        pushes: pushes.to_vec(),
        ..Activity::default()
    }
}

/// A poll of merge request !1 by `author_id` alone, its activity read.
fn poll_one(author_id: u64, activity: Activity) -> Polled {
    let requests = vec![request(APP, 1, author_id, false)];
    polled(requests, vec![((APP, 1), activity)])
}

/// The state after a first, silent poll of merge request !1.
fn known_one(author_id: u64, activity: Activity) -> SeenState {
    let mut state = SeenState::default();
    assert!(check(&mut state, &poll_one(author_id, activity)).is_empty());
    state
}

/// What each toast of a check of merge request !1 says after its project and !iid.
fn toasts(state: &mut SeenState, author_id: u64, activity: Activity) -> Vec<String> {
    let poll = poll_one(author_id, activity);
    let alerts = state.check(URL, &poll, &Reminding::default());
    let words = |alert: Alert| alert.text().replace("group/p10 !1 · ", "");
    alerts.into_iter().map(words).collect()
}

/// Whether merge request !1 by `author_id` shows a dot with `activity` read.
fn dot(state: &SeenState, author_id: u64, activity: &Activity) -> bool {
    let notes = NoteTimes::of(activity, ADA);
    state.is_new(URL, &request(APP, 1, author_id, false), Some(notes))
}

#[test]
fn an_approval_by_someone_else_alerts_once_and_sets_no_dot() {
    let by = |users: &[u64]| approved(Activity::default(), users);
    let mut state = known_one(ADA, by(&[]));
    assert_eq!(toasts(&mut state, ADA, by(&[BOB])), ["Approved by User 2"]);
    assert!(toasts(&mut state, ADA, by(&[BOB])).is_empty(), "once");
    assert!(!dot(&state, ADA, &by(&[BOB])));
    assert!(
        toasts(&mut state, ADA, by(&[ADA, BOB])).is_empty(),
        "the user's own"
    );
    assert_eq!(
        toasts(&mut state, ADA, by(&[BOB, CAROL, 4])),
        ["Approved by 2"],
        "the new ones only"
    );
}

#[test]
fn a_withdrawn_approval_is_silent_and_alerts_again_when_given_back() {
    let by = |users: &[u64]| approved(Activity::default(), users);
    let mut state = known_one(ADA, by(&[BOB]));
    assert!(toasts(&mut state, ADA, by(&[])).is_empty());
    assert_eq!(toasts(&mut state, ADA, by(&[BOB])), ["Approved by User 2"]);
}

#[test]
fn approvals_on_someone_elses_merge_request_never_alert() {
    let mut state = known_one(BOB, Activity::default());
    let carol = approved(Activity::default(), &[CAROL]);
    assert!(toasts(&mut state, BOB, carol).is_empty());
}

#[test]
fn the_last_open_thread_resolved_by_someone_else_alerts_once_and_sets_no_dot() {
    let open = || bobs_thread(None);
    let by_bob = || bobs_thread(Some((400, Some(BOB))));
    let mut state = known_one(ADA, threads(vec![open(), open()]));
    let one_left = threads(vec![by_bob(), open()]);
    assert!(
        toasts(&mut state, ADA, one_left).is_empty(),
        "the count alone"
    );
    let none_left = || threads(vec![by_bob(), by_bob()]);
    assert_eq!(toasts(&mut state, ADA, none_left()), ["No open threads"]);
    assert!(toasts(&mut state, ADA, none_left()).is_empty(), "once");
    assert!(!dot(&state, ADA, &none_left()));
    toasts(&mut state, ADA, threads(vec![by_bob(), open()]));
    assert_eq!(
        toasts(&mut state, ADA, none_left()),
        ["No open threads"],
        "opened again, then resolved"
    );
}

#[test]
fn threads_the_user_or_nobody_known_resolved_last_never_alert() {
    let by = |at, user| bobs_thread(Some((at, user)));
    for (last, says) in [(Some(ADA), false), (None, false), (Some(CAROL), true)] {
        let mut state = known_one(ADA, threads(vec![by(300, Some(BOB)), bobs_thread(None)]));
        let resolved = threads(vec![by(400, last), by(300, Some(BOB))]);
        let toasted = !toasts(&mut state, ADA, resolved).is_empty();
        assert_eq!(toasted, says, "resolved last by {last:?}");
    }
}

#[test]
fn news_of_one_check_make_one_toast_and_a_comment_covers_the_threads() {
    let mut state = known_one(ADA, threads(vec![bobs_thread(None)]));
    let resolved = || threads(vec![bobs_thread(Some((400, Some(BOB))))]);
    let mut both = state.clone();
    assert_eq!(
        toasts(&mut both, ADA, approved(resolved(), &[BOB])),
        ["Approved by User 2 · No open threads"]
    );
    let commented = || {
        let mut read = approved(resolved(), &[CAROL]);
        read.threads.extend(activity(&[(BOB, 390)]).threads);
        read
    };
    assert_eq!(
        toasts(&mut state, ADA, commented()),
        ["User 2 commented · Approved by User 3"]
    );
    assert!(
        toasts(&mut state, ADA, commented()).is_empty(),
        "the threads are recorded too"
    );
}

#[test]
fn a_push_or_reply_after_the_users_note_alerts_to_recheck_once_with_a_dot() {
    for moved in [
        discussed(&[(ADA, 300)], &[400]),
        discussed(&[(ADA, 300), (BOB, 400)], &[]),
    ] {
        let mut state = known_one(BOB, discussed(&[(ADA, 300)], &[100]));
        assert_eq!(toasts(&mut state, BOB, moved.clone()), ["To re-check"]);
        assert!(dot(&state, BOB, &moved));
        assert!(toasts(&mut state, BOB, moved.clone()).is_empty(), "once");
        assert!(dot(&state, BOB, &moved), "until seen");
    }
}

#[test]
fn to_recheck_once_read_waits_for_the_users_next_note() {
    let mut state = known_one(BOB, discussed(&[(ADA, 300)], &[]));
    let pushed = discussed(&[(ADA, 300)], &[400]);
    toasts(&mut state, BOB, pushed.clone());
    assert!(state.mark_read(URL, (APP, 1), 0), "the mark alone");
    assert!(!dot(&state, BOB, &pushed));
    let again = discussed(&[(ADA, 300)], &[400, 500]);
    assert!(toasts(&mut state, BOB, again.clone()).is_empty());
    assert!(!dot(&state, BOB, &again), "no dot either");
    let answered = discussed(&[(ADA, 300), (ADA, 600)], &[400, 500]);
    assert!(toasts(&mut state, BOB, answered).is_empty());
    let moved = discussed(&[(ADA, 300), (ADA, 600)], &[400, 500, 700]);
    assert_eq!(toasts(&mut state, BOB, moved), ["To re-check"]);
    let deleted = discussed(&[(ADA, 300)], &[400, 500, 700]);
    assert!(
        toasts(&mut state, BOB, deleted).is_empty(),
        "the user deleted the later note"
    );
}

#[test]
fn a_newer_note_of_the_user_clears_the_to_recheck_dot() {
    let mut state = known_one(BOB, discussed(&[(ADA, 300)], &[]));
    toasts(&mut state, BOB, discussed(&[(ADA, 300)], &[400]));
    let answered = discussed(&[(ADA, 300), (ADA, 500)], &[400]);
    assert!(toasts(&mut state, BOB, answered.clone()).is_empty());
    assert!(!dot(&state, BOB, &answered));
}

/// `activity` with Ada's approval standing since `approved_at`.
fn approved_by_ada(activity: Activity, approved_at: i64) -> Activity {
    let mut read = approved(activity, &[ADA]);
    read.approvers[0].approved_at = Some(approved_at);
    read
}

#[test]
fn approving_clears_the_dot_and_a_later_push_alerts_to_recheck_once() {
    let mut state = known_one(BOB, discussed(&[(ADA, 300)], &[]));
    let pushed = discussed(&[(ADA, 300)], &[400]);
    assert_eq!(toasts(&mut state, BOB, pushed.clone()), ["To re-check"]);
    let after = approved_by_ada(pushed, 500);
    assert!(toasts(&mut state, BOB, after.clone()).is_empty());
    assert!(!dot(&state, BOB, &after), "read, like a note does");
    let again = approved_by_ada(discussed(&[(ADA, 300)], &[400, 600]), 500);
    assert_eq!(toasts(&mut state, BOB, again.clone()), ["To re-check"]);
    assert!(dot(&state, BOB, &again));
    assert!(toasts(&mut state, BOB, again).is_empty(), "once");
}

#[test]
fn an_approval_removed_after_its_to_recheck_alert_doesnt_alert_again() {
    let mut state = known_one(BOB, discussed(&[(ADA, 300)], &[]));
    let mut pushed = approved_by_ada(discussed(&[(ADA, 300)], &[600]), 500);
    pushed.approval_notes = vec![ApprovalNote {
        username: "ada".to_owned(),
        user_id: ADA,
        created: 502,
        approved: true,
    }];
    assert_eq!(toasts(&mut state, BOB, pushed.clone()), ["To re-check"]);
    pushed.approvers.clear();
    assert!(toasts(&mut state, BOB, pushed.clone()).is_empty());
    assert!(dot(&state, BOB, &pushed), "still not seen");
}

#[test]
fn an_approval_alone_opens_a_new_merge_request_and_reads_the_comments_before_it() {
    let mut state = known(Vec::new(), Vec::new());
    let commented = discussed(&[(CAROL, 400)], &[]);
    check(&mut state, &poll_one(BOB, commented.clone()));
    assert!(dot(&state, BOB, &commented));
    assert!(!dot(&state, BOB, &approved_by_ada(commented, 500)));
    let undated = approved(discussed(&[(CAROL, 400)], &[]), &[ADA]);
    assert!(dot(&state, BOB, &undated), "nothing says what it read");
}

#[test]
fn an_undated_or_withdrawn_approval_never_alerts() {
    let mut state = known_one(BOB, discussed(&[(ADA, 300)], &[]));
    let undated = approved(discussed(&[(ADA, 300)], &[400]), &[ADA]);
    assert!(toasts(&mut state, BOB, undated).is_empty());
    let mut state = known_one(BOB, approved_by_ada(Activity::default(), 300));
    let withdrawn = discussed(&[], &[400]);
    assert!(toasts(&mut state, BOB, withdrawn).is_empty());
}

#[test]
fn a_hidden_draft_never_alerts_to_recheck() {
    let mut state = known_one(BOB, discussed(&[(ADA, 300)], &[]));
    // A poll never reads the activity of someone else's Draft.
    let draft = polled(vec![request(APP, 1, BOB, true)], Vec::new());
    assert!(check(&mut state, &draft).is_empty());
    let pushed = discussed(&[(ADA, 300)], &[400]);
    let ready = poll_one(BOB, pushed.clone());
    assert_eq!(check(&mut state, &ready), [AlertKind::ReadyForReview]);
    assert!(!dot(&state, BOB, &pushed));
    assert!(toasts(&mut state, BOB, pushed).is_empty(), "recorded");
    let moved = discussed(&[(ADA, 300), (ADA, 500)], &[400, 600]);
    assert_eq!(toasts(&mut state, BOB, moved), ["To re-check"]);
}

/// A thread of `notes` (author, time) that can be resolved, open or resolved by Bob at a time.
fn users_thread(notes: &[(u64, i64)], resolved_at: Option<i64>) -> Thread {
    Thread {
        notes: activity(notes).notes().cloned().collect(),
        ..bobs_thread(resolved_at.map(|at| (at, Some(BOB))))
    }
}

/// Ada's two threads, written in at 300: each open, or resolved by Bob at a time.
fn two_threads(resolved: [Option<i64>; 2], pushes: &[i64]) -> Activity {
    Activity {
        pushes: pushes.to_vec(),
        ..threads(resolved.map(|at| users_thread(&[(ADA, 300)], at)).to_vec())
    }
}

const ALL_DEALT_WITH: &str = "All your threads are dealt with";

#[test]
fn threads_dealt_with_after_a_first_push_alert_a_second_time_with_a_dot() {
    let mut state = known_one(BOB, two_threads([None, None], &[]));
    let first = two_threads([Some(400), None], &[400]);
    assert_eq!(toasts(&mut state, BOB, first), ["To re-check"]);
    state.mark_read(URL, (APP, 1), 450);
    let pushed = two_threads([Some(400), None], &[400, 500]);
    assert!(toasts(&mut state, BOB, pushed).is_empty(), "every push");
    let all = || two_threads([Some(400), Some(600)], &[400, 500]);
    assert_eq!(toasts(&mut state, BOB, all()), [ALL_DEALT_WITH]);
    assert!(dot(&state, BOB, &all()));
    assert!(toasts(&mut state, BOB, all()).is_empty(), "once");
    state.mark_read(URL, (APP, 1), 650);
    assert!(!dot(&state, BOB, &all()));
}

#[test]
fn threads_only_resolved_alert_once_for_both() {
    let mut state = known_one(BOB, two_threads([None, None], &[]));
    let some = two_threads([Some(400), None], &[]);
    assert!(toasts(&mut state, BOB, some).is_empty(), "some of them");
    let all = two_threads([Some(400), Some(500)], &[]);
    assert_eq!(toasts(&mut state, BOB, all), [ALL_DEALT_WITH]);
    let pushed = two_threads([Some(400), Some(500)], &[600]);
    assert!(
        toasts(&mut state, BOB, pushed).is_empty(),
        "To re-check is used up"
    );
}

#[test]
fn a_first_push_that_deals_with_the_only_thread_makes_one_alert() {
    let one = |resolved_at, pushes: &[i64]| Activity {
        pushes: pushes.to_vec(),
        ..threads(vec![users_thread(&[(ADA, 300)], resolved_at)])
    };
    let mut state = known_one(BOB, one(None, &[]));
    assert_eq!(
        toasts(&mut state, BOB, one(Some(400), &[390])),
        ["Your thread is dealt with"]
    );
    assert!(toasts(&mut state, BOB, one(Some(400), &[390, 500])).is_empty());
}

#[test]
fn threads_reopened_then_resolved_again_wait_for_the_users_next_note() {
    let mut state = known_one(BOB, two_threads([None, None], &[]));
    toasts(&mut state, BOB, two_threads([Some(400), Some(400)], &[]));
    toasts(&mut state, BOB, two_threads([Some(400), None], &[]));
    let again = two_threads([Some(400), Some(500)], &[]);
    assert!(toasts(&mut state, BOB, again).is_empty());
    let noted = |resolved_at| {
        let new = users_thread(&[(ADA, 600)], resolved_at);
        threads(vec![users_thread(&[(ADA, 300)], Some(500)), new])
    };
    assert!(toasts(&mut state, BOB, noted(None)).is_empty());
    assert_eq!(toasts(&mut state, BOB, noted(Some(700))), [ALL_DEALT_WITH]);
}

#[test]
fn threads_the_user_resolved_last_record_nothing() {
    let resolved_by = |user| {
        let by_user = Thread {
            resolved_by: Some(user),
            ..users_thread(&[(ADA, 300)], Some(500))
        };
        threads(vec![by_user])
    };
    let mut state = known_one(BOB, two_threads([None, None], &[]));
    let before = state.clone();
    assert!(toasts(&mut state, BOB, resolved_by(ADA)).is_empty());
    assert_eq!(state, before);
    let by_bob = toasts(&mut state, BOB, resolved_by(BOB));
    assert_eq!(by_bob, ["Your thread is dealt with"]);
}

#[test]
fn a_hidden_drafts_threads_dealt_with_are_only_recorded() {
    let mut state = known_one(BOB, two_threads([None, None], &[]));
    let draft = polled(vec![request(APP, 1, BOB, true)], Vec::new());
    assert!(check(&mut state, &draft).is_empty());
    let all = || two_threads([Some(400), Some(400)], &[]);
    let ready = poll_one(BOB, all());
    assert_eq!(check(&mut state, &ready), [AlertKind::ReadyForReview]);
    assert!(toasts(&mut state, BOB, all()).is_empty());
}

/// Merge request !1 as an older version's file kept it: without the threads dealt with, "To
/// re-check" never alerted.
fn without_dealt_with() -> SeenState {
    let entry = r#"{"alerted":200,"read":200,"rechecked":0}"#;
    let text = format!(r#"{{"instances":{{"{URL}":{{"projects":{{"10":{{"1":{entry}}}}}}}}}}}"#);
    serde_json::from_str(&text).unwrap()
}

#[test]
fn an_older_file_records_threads_dealt_with_silently_but_a_push_still_alerts() {
    let mut state = without_dealt_with();
    let resolved = two_threads([Some(400), Some(400)], &[]);
    assert!(toasts(&mut state, BOB, resolved.clone()).is_empty());
    assert!(!dot(&state, BOB, &resolved));
    let seen = state.seen(URL, (APP, 1)).unwrap();
    assert_eq!((seen.rechecked, seen.dealt_with), (Some(300), Some(300)));
    let mut state = without_dealt_with();
    let pushed = || two_threads([Some(400), Some(400)], &[500]);
    assert_eq!(toasts(&mut state, BOB, pushed()), ["To re-check"]);
    assert!(toasts(&mut state, BOB, pushed()).is_empty(), "both used up");
}

#[test]
fn a_projects_first_check_records_where_reviews_stand_silently() {
    let resolved = threads(vec![bobs_thread(None)]);
    let mine = approved(resolved, &[BOB]);
    let state = known_one(ADA, mine);
    let seen = state.seen(URL, (APP, 1)).unwrap();
    assert_eq!(seen.approvers, Some(BTreeSet::from([BOB])));
    assert_eq!((seen.open_threads, seen.rechecked), (Some(true), None));
    let pushed = discussed(&[(ADA, 300)], &[400]);
    let mut state = known_one(BOB, pushed.clone());
    assert!(!dot(&state, BOB, &pushed));
    assert!(toasts(&mut state, BOB, pushed).is_empty());
}

#[test]
fn a_merge_request_appearing_in_a_known_project_alerts_what_already_happened() {
    let mut state = known(Vec::new(), Vec::new());
    let mine = approved(Activity::default(), &[BOB]);
    assert_eq!(toasts(&mut state, ADA, mine), ["Approved by User 2"]);
    let mut state = known(Vec::new(), Vec::new());
    let pushed = discussed(&[(ADA, 300)], &[400]);
    assert_eq!(
        toasts(&mut state, BOB, pushed),
        ["Opened by User 2 · To re-check"]
    );
    let mut state = known(Vec::new(), Vec::new());
    let resolved = two_threads([Some(400), Some(400)], &[]);
    let opened = format!("Opened by User 2 · {ALL_DEALT_WITH}");
    assert_eq!(toasts(&mut state, BOB, resolved), [opened]);
}

#[test]
fn an_activity_not_read_leaves_the_review_as_it_was() {
    let mut state = known_one(ADA, threads(vec![bobs_thread(None)]));
    let before = state.clone();
    let mine = vec![request(APP, 1, ADA, false)];
    let mut failed = polled(mine.clone(), Vec::new());
    assert!(check(&mut state, &failed).is_empty());
    let failure = Failure::Failed("down".to_owned());
    failed.reviews.push(((APP, 1), Err(failure)));
    assert!(check(&mut state, &failed).is_empty());
    assert_eq!(state, before);
}

#[test]
fn days_offline_make_one_toast_per_merge_request() {
    let mut state = known_one(ADA, threads(vec![bobs_thread(None)]));
    let mut read = threads(vec![bobs_thread(Some((900, Some(CAROL))))]);
    read.threads
        .extend(activity(&[(BOB, 500), (CAROL, 600)]).threads);
    assert_eq!(
        toasts(&mut state, ADA, approved(read, &[BOB, CAROL])),
        ["2 new comments · Approved by 2"]
    );
}

#[test]
fn a_review_alert_beats_a_reminder() {
    let mut state = known_one(ADA, Activity::default());
    let poll = poll_one(ADA, approved(Activity::default(), &[BOB]));
    let news = remind(&mut state, &poll, &reminding(200 + DAY, &[(APP, 1)]));
    assert!(matches!(news.as_slice(), [AlertKind::Approved { .. }]));
}

#[test]
fn a_file_without_the_review_or_with_an_unknown_one_records_it_silently() {
    let entries = [
        r#"{"alerted":200,"read":200}"#,
        r#"{"alerted":200,"read":200,"approvers":"x","open_threads":{},"rechecked":[1],
            "dealt_with":{},"unseen_news":"y","failed_pipeline":-1,"ready_to_merge":7,
            "reviewer":"z"}"#,
    ];
    for entry in entries {
        let text =
            format!(r#"{{"instances":{{"{URL}":{{"projects":{{"10":{{"1":{entry}}}}}}}}}}}"#);
        let before: SeenState = serde_json::from_str(&text).unwrap();
        assert_eq!(before.seen(URL, (APP, 1)).unwrap().read, 200, "kept");
        let mut mine = before.clone();
        let one = |users: &[u64]| approved(threads(vec![bobs_thread(None)]), users);
        assert!(toasts(&mut mine, ADA, one(&[BOB])).is_empty());
        assert_eq!(
            toasts(&mut mine, ADA, one(&[BOB, CAROL])),
            ["Approved by User 3"]
        );
        let mut theirs = before;
        let pushed = || discussed(&[(ADA, 300)], &[400]);
        assert!(toasts(&mut theirs, BOB, pushed()).is_empty());
        assert!(!dot(&theirs, BOB, &pushed()));
    }
}

#[test]
fn the_review_is_kept_in_the_file() {
    let mut state = known_one(BOB, discussed(&[(ADA, 300)], &[]));
    toasts(&mut state, BOB, discussed(&[(ADA, 300)], &[400]));
    let text = serde_json::to_string(&state).unwrap();
    assert!(
        text.contains(r#""rechecked":300,"dealt_with":0,"unseen_news":300"#),
        "{text}"
    );
    assert_eq!(serde_json::from_str::<SeenState>(&text).unwrap(), state);
    let state = known_one(ADA, approved(threads(vec![bobs_thread(None)]), &[BOB]));
    let text = serde_json::to_string(&state).unwrap();
    assert!(
        text.contains(r#""approvers":[2],"open_threads":true"#),
        "{text}"
    );
    assert_eq!(serde_json::from_str::<SeenState>(&text).unwrap(), state);
}

/// A poll of Ada's merge request !1, its activity read (none: that read failed), its pipeline
/// being `id`, failed or not.
fn pipeline_poll(activity: Option<Activity>, id: u64, failed: bool) -> Polled {
    let down = || Failure::Failed("down".to_owned());
    let stage = if failed {
        PipelineStage::Failed
    } else {
        PipelineStage::Running
    };
    let checks = MergeChecks {
        pipeline: Some(Pipeline { id, stage }),
        ..no_pipeline()
    };
    Polled {
        reviews: vec![((APP, 1), activity.ok_or_else(down))],
        checks: vec![((APP, 1), Ok(checks))],
        ..polled(vec![request(APP, 1, ADA, false)], Vec::new())
    }
}

#[test]
fn a_failed_pipeline_alerts_once_per_pipeline_with_a_dot() {
    let quiet = Activity::default;
    let poll = |id, failed| pipeline_poll(Some(quiet()), id, failed);
    let mut state = known_one(ADA, quiet());
    assert!(check(&mut state, &poll(31, false)).is_empty(), "running");
    assert!(!dot(&state, ADA, &quiet()));
    let failed = [AlertKind::PipelineFailed];
    assert_eq!(check(&mut state, &poll(31, true)), failed);
    assert!(dot(&state, ADA, &quiet()));
    assert!(check(&mut state, &poll(31, true)).is_empty(), "once");
    assert!(dot(&state, ADA, &quiet()), "until seen");
    assert!(state.mark_read(URL, (APP, 1), 200));
    assert!(!dot(&state, ADA, &quiet()));
    check(&mut state, &poll(31, false));
    assert!(check(&mut state, &poll(31, true)).is_empty(), "retried");
    assert!(!dot(&state, ADA, &quiet()));
    assert_eq!(check(&mut state, &poll(32, true)), failed, "a new one");
    assert!(check(&mut state, &poll(31, true)).is_empty(), "back to it");
    assert!(check(&mut state, &poll(32, true)).is_empty());
}

#[test]
fn a_draft_of_the_users_alerts_its_failed_pipeline() {
    let draft = || vec![request(APP, 1, ADA, true)];
    let mut state = known(draft(), Vec::new());
    let poll = Polled {
        projects: vec![(project(APP), Ok(draft()))],
        ..pipeline_poll(Some(Activity::default()), 31, true)
    };
    assert_eq!(check(&mut state, &poll), [AlertKind::PipelineFailed]);
}

#[test]
fn a_failed_pipeline_is_silent_at_first_sight_but_not_on_a_new_merge_request() {
    let poll = pipeline_poll(Some(Activity::default()), 31, true);
    let mut state = SeenState::default();
    assert!(check(&mut state, &poll).is_empty(), "the project's first");
    assert!(check(&mut state, &poll).is_empty());
    assert!(!dot(&state, ADA, &Activity::default()));
    let mut state = known(Vec::new(), Vec::new());
    assert_eq!(check(&mut state, &poll), [AlertKind::PipelineFailed]);
}

#[test]
fn a_pipeline_not_read_leaves_the_last_one_as_it_was() {
    let failed = pipeline_poll(Some(Activity::default()), 31, true);
    let mut state = known_one(ADA, Activity::default());
    check(&mut state, &failed);
    let before = state.clone();
    let mut unread = failed.clone();
    unread.checks[0].1 = Err(Failure::Failed("down".to_owned()));
    assert!(check(&mut state, &unread).is_empty());
    assert_eq!(state, before);
    // Not read at the project's first check: the next one still only records.
    let mut state = SeenState::default();
    check(&mut state, &unread);
    assert_eq!(state.seen(URL, (APP, 1)).unwrap().failed_pipeline, None);
    assert!(check(&mut state, &failed).is_empty());
}

#[test]
fn a_failed_pipeline_joins_the_other_news_last_and_beats_a_reminder() {
    let mut state = known_one(ADA, Activity::default());
    let news = approved(activity(&[(BOB, 300)]), &[CAROL]);
    let alerts = state.check(
        URL,
        &pipeline_poll(Some(news.clone()), 31, true),
        &Reminding::default(),
    );
    let texts: Vec<String> = alerts.iter().map(Alert::text).collect();
    assert_eq!(
        texts,
        ["group/p10 !1 · User 2 commented · Approved by User 3 · Pipeline failed"]
    );
    let poll = pipeline_poll(Some(news), 32, true);
    let news = remind(&mut state, &poll, &reminding(200 + DAY, &[(APP, 1)]));
    assert_eq!(news, [AlertKind::PipelineFailed]);
}

#[test]
fn only_a_newer_note_of_the_user_clears_the_failed_pipelines_dot() {
    // The note at 190 came since the last read; the merge request was updated at 200.
    let old = || activity(&[(ADA, 190)]);
    for read in [Some(old()), None] {
        let mut state = known(Vec::new(), Vec::new());
        check(&mut state, &poll_one(ADA, Activity::default()));
        let alerted = check(&mut state, &pipeline_poll(read, 31, true));
        assert_eq!(alerted, [AlertKind::PipelineFailed]);
        check(&mut state, &pipeline_poll(Some(old()), 31, true));
        assert!(dot(&state, ADA, &old()), "an old note keeps it");
        let newer = activity(&[(ADA, 190), (ADA, 201)]);
        check(&mut state, &pipeline_poll(Some(newer.clone()), 31, true));
        assert!(!dot(&state, ADA, &newer));
    }
}

#[test]
fn the_failed_pipeline_is_kept_in_the_file_and_one_without_it_records_silently() {
    let poll = |id| pipeline_poll(Some(Activity::default()), id, true);
    let mut state = known_one(ADA, Activity::default());
    check(&mut state, &poll(31));
    let text = serde_json::to_string(&state).unwrap();
    assert!(text.contains(r#""failed_pipeline":31"#), "{text}");
    assert_eq!(serde_json::from_str::<SeenState>(&text).unwrap(), state);
    for older in ["", r#""failed_pipeline":"x","#] {
        let text = text.replace(r#""failed_pipeline":31,"#, older);
        let mut state: SeenState = serde_json::from_str(&text).unwrap();
        assert_eq!(state.seen(URL, (APP, 1)).unwrap().failed_pipeline, None);
        assert!(check(&mut state, &poll(32)).is_empty());
        assert_eq!(check(&mut state, &poll(33)), [AlertKind::PipelineFailed]);
    }
}

/// A poll of Ada's merge request !1, GitLab answering `status` (none: that read failed).
fn merge_poll(status: Option<&str>) -> Polled {
    let checks = status.map(|status| MergeChecks {
        pipeline: None,
        status: MergeStatus::new(Some(status), false, None),
    });
    let checks = checks.ok_or_else(|| Failure::Failed("down".to_owned()));
    Polled {
        checks: vec![((APP, 1), checks)],
        ..poll_one(ADA, Activity::default())
    }
}

/// What each of `statuses`, polled in turn, alerts.
fn merge_alerts(state: &mut SeenState, statuses: &[Option<&str>]) -> Vec<usize> {
    let alerted = |status: &Option<&str>| {
        let news = check(state, &merge_poll(*status));
        assert!(news.iter().all(|kind| *kind == AlertKind::ReadyToMerge));
        news.len()
    };
    statuses.iter().map(alerted).collect()
}

#[test]
fn becoming_ready_to_merge_alerts_once_each_time() {
    let (ready, blocked) = (Some("mergeable"), Some("not_approved"));
    let (unchecked, unread) = (Some("unchecked"), None);
    for (statuses, alerts) in [
        (vec![blocked, ready, ready], vec![0, 1, 0]),
        (vec![blocked, ready, unchecked, ready], vec![0, 1, 0, 0]),
        (vec![blocked, ready, unread, ready], vec![0, 1, 0, 0]),
        (vec![blocked, unchecked, ready], vec![0, 0, 1]),
        (vec![blocked, ready, blocked, ready], vec![0, 1, 0, 1]),
        (vec![ready, blocked, ready], vec![0, 0, 1]),
        (vec![unchecked, unread, ready, ready], vec![0, 0, 0, 0]),
    ] {
        // Known with nothing recorded, seen for the first time, then just appeared.
        let states = [
            known_one(ADA, Activity::default()),
            SeenState::default(),
            known(Vec::new(), Vec::new()),
        ];
        for mut state in states {
            assert_eq!(merge_alerts(&mut state, &statuses), alerts, "{statuses:?}");
        }
    }
}

#[test]
fn a_push_whose_pipeline_passes_alerts_again_even_if_gitlab_was_still_computing() {
    let mut state = known_one(ADA, Activity::default());
    merge_alerts(&mut state, &[Some("not_approved"), Some("mergeable")]);
    let unchecked = |conflicts, stage| {
        let status = MergeStatus::new(Some("unchecked"), conflicts, stage);
        let pipeline = None;
        Polled {
            checks: vec![((APP, 1), Ok(MergeChecks { pipeline, status }))],
            ..merge_poll(None)
        }
    };
    let passed = Some(PipelineStage::Passed);
    for (poll, alerts) in [
        (unchecked(false, Some(PipelineStage::Running)), 1),
        (unchecked(true, None), 1),
        (unchecked(false, passed), 0),
    ] {
        assert!(check(&mut state, &poll).is_empty());
        assert_eq!(merge_alerts(&mut state, &[Some("mergeable")]), [alerts]);
    }
}

#[test]
fn ready_to_merge_sets_the_dot_until_read() {
    let mut state = known_one(ADA, Activity::default());
    merge_alerts(&mut state, &[Some("mergeable")]);
    assert!(!dot(&state, ADA, &Activity::default()), "only recorded");
    merge_alerts(&mut state, &[Some("conflict")]);
    assert!(!dot(&state, ADA, &Activity::default()));
    merge_alerts(&mut state, &[Some("mergeable"), Some("mergeable")]);
    assert!(dot(&state, ADA, &Activity::default()));
    assert!(state.mark_read(URL, (APP, 1), 200));
    assert!(!dot(&state, ADA, &Activity::default()));
    merge_alerts(&mut state, &[Some("mergeable")]);
    assert!(!dot(&state, ADA, &Activity::default()));
}

#[test]
fn a_draft_ready_otherwise_alerts_once_out_of_draft() {
    let mut state = known(vec![request(APP, 1, ADA, true)], Vec::new());
    let draft = Polled {
        projects: vec![(project(APP), Ok(vec![request(APP, 1, ADA, true)]))],
        ..merge_poll(Some("mergeable"))
    };
    assert!(check(&mut state, &draft).is_empty());
    assert_eq!(merge_alerts(&mut state, &[Some("mergeable")]), [1]);
}

#[test]
fn ready_to_merge_comes_last_and_beats_a_reminder() {
    let mut state = known_one(ADA, Activity::default());
    merge_alerts(&mut state, &[Some("not_approved")]);
    let poll = Polled {
        checks: merge_poll(Some("mergeable")).checks,
        ..poll_one(ADA, approved(activity(&[(CAROL, 300)]), &[BOB]))
    };
    let due = reminding(200 + DAY, &[(APP, 1)]);
    let alerts = state.check(URL, &poll, &due);
    let texts: Vec<String> = alerts.iter().map(Alert::text).collect();
    assert_eq!(
        texts,
        ["group/p10 !1 · User 3 commented · Approved by User 2 · Ready to merge"]
    );
}

#[test]
fn whether_it_was_ready_is_kept_in_the_file() {
    let mut state = known_one(ADA, Activity::default());
    merge_alerts(&mut state, &[Some("not_approved")]);
    let text = serde_json::to_string(&state).unwrap();
    assert!(text.contains(r#""ready_to_merge":false"#), "{text}");
    let mut state: SeenState = serde_json::from_str(&text).unwrap();
    assert_eq!(merge_alerts(&mut state, &[Some("mergeable")]), [1]);
}

/// Merge request !`iid` by Bob, reviewed by `reviewers`.
fn bobs(iid: u64, draft: bool, reviewers: &[u64]) -> MergeRequest {
    let reviewer = |&id: &u64| Reviewer {
        id,
        name: format!("User {id}"),
    };
    MergeRequest {
        reviewers: reviewers.iter().map(reviewer).collect(),
        ..request(APP, iid, BOB, draft)
    }
}

/// A check with "Only notify me of merge requests I review" on, reminders off.
fn check_my_reviews(state: &mut SeenState, polled: &Polled) -> Vec<AlertKind> {
    let my_reviews = Reminding {
        scope: NotifyScope::MyReviews,
        ..Reminding::default()
    };
    remind(state, polled, &my_reviews)
}

/// Bob's merge request alone, listed with `reviewers`, its activity not read.
fn poll_bobs(draft: bool, reviewers: &[u64]) -> Polled {
    polled(vec![bobs(1, draft, reviewers)], Vec::new())
}

#[test]
fn alerts_left_out_are_recorded_as_if_shown_and_never_come_later() {
    let recheck = || vec![((APP, 1), discussed(&[(ADA, 300)], &[400]))];
    let first = vec![bobs(1, false, &[CAROL]), bobs(2, true, &[])];
    let commented = vec![((APP, 1), discussed(&[(ADA, 300)], &[]))];
    let mut everyone = known(first.clone(), commented);
    let mut my_reviews = everyone.clone();
    let next = vec![
        bobs(1, false, &[CAROL]),
        bobs(2, false, &[]),
        bobs(3, false, &[]),
    ];
    let poll = polled(next.clone(), recheck());
    let shown = [AlertKind::ToRecheck, AlertKind::ReadyForReview, opened(BOB)];
    assert_eq!(check(&mut everyone, &poll), shown);
    assert!(check_my_reviews(&mut my_reviews, &poll).is_empty());
    assert_eq!(my_reviews, everyone, "the same marks, dots included");
    let pushed = discussed(&[(ADA, 300)], &[400]);
    assert!(my_reviews.is_new(URL, &next[0], Some(NoteTimes::of(&pushed, ADA))));
    assert!(check(&mut my_reviews, &poll).is_empty(), "off again");
}

#[test]
fn only_the_users_own_and_those_they_review_alert_with_the_switch_on() {
    let mut state = known(vec![request(APP, 1, ADA, false)], Vec::new());
    let requests = vec![
        request(APP, 1, ADA, false),
        bobs(2, false, &[CAROL, ADA]),
        bobs(3, false, &[CAROL]),
        bobs(4, false, &[]),
    ];
    let poll = polled(requests, vec![((APP, 1), activity(&[(BOB, 300)]))]);
    let commented = AlertKind::Commented {
        name: "User 2".to_owned(),
    };
    assert_eq!(
        check_my_reviews(&mut state, &poll),
        [commented, opened(BOB)],
        "a first appearance with the user as reviewer says Opened only"
    );
    assert!(check_my_reviews(&mut state, &poll).is_empty(), "once");
}

#[test]
fn being_asked_to_review_a_known_merge_request_alerts_once_per_ask_without_a_dot() {
    let mut state = known(vec![bobs(1, false, &[CAROL])], Vec::new());
    let (asked, removed) = (poll_bobs(false, &[CAROL, ADA]), poll_bobs(false, &[CAROL]));
    assert_eq!(
        check_my_reviews(&mut state, &asked),
        [AlertKind::AskedToReview]
    );
    assert_eq!(AlertKind::AskedToReview.text(), "You were asked to review");
    assert!(!is_new(&state, &bobs(1, false, &[ADA]), None), "no dot");
    assert!(check_my_reviews(&mut state, &asked).is_empty(), "once");
    assert!(check_my_reviews(&mut state, &removed).is_empty());
    assert_eq!(
        check_my_reviews(&mut state, &asked),
        [AlertKind::AskedToReview],
        "asked again"
    );
}

#[test]
fn being_asked_with_the_switch_off_is_recorded_silently() {
    let mut state = known(vec![bobs(1, false, &[])], Vec::new());
    let asked = poll_bobs(false, &[ADA]);
    assert!(check(&mut state, &asked).is_empty());
    assert_eq!(state.seen(URL, (APP, 1)).unwrap().reviewer, Some(true));
    assert!(
        check_my_reviews(&mut state, &asked).is_empty(),
        "turned on later"
    );
    assert!(check(&mut state, &poll_bobs(false, &[])).is_empty());
    assert_eq!(
        check_my_reviews(&mut state, &asked),
        [AlertKind::AskedToReview],
        "the removal was recorded with the switch off"
    );
}

#[test]
fn being_asked_on_a_hidden_draft_is_said_by_ready_for_review_only() {
    let mut state = known(vec![bobs(1, true, &[])], Vec::new());
    let asked_on_draft = poll_bobs(true, &[ADA]);
    assert!(check_my_reviews(&mut state, &asked_on_draft).is_empty());
    let ready = poll_bobs(false, &[ADA]);
    assert_eq!(
        check_my_reviews(&mut state, &ready),
        [AlertKind::ReadyForReview]
    );
    let mut state = known(vec![bobs(1, true, &[])], Vec::new());
    assert_eq!(
        check_my_reviews(&mut state, &ready),
        [AlertKind::ReadyForReview],
        "asked and out of Draft between two checks"
    );
}

#[test]
fn whether_the_user_reviews_is_recorded_silently_when_missing_and_kept_in_the_file() {
    let entry = r#"{"alerted":200,"read":200}"#;
    let text = format!(r#"{{"instances":{{"{URL}":{{"projects":{{"10":{{"1":{entry}}}}}}}}}}}"#);
    let mut state: SeenState = serde_json::from_str(&text).unwrap();
    let asked = poll_bobs(false, &[ADA]);
    assert!(check_my_reviews(&mut state, &asked).is_empty(), "missing");
    let text = serde_json::to_string(&state).unwrap();
    assert!(text.contains(r#""reviewer":true"#), "{text}");
    assert_eq!(serde_json::from_str::<SeenState>(&text).unwrap(), state);
    let mut state = SeenState::default();
    assert!(
        check_my_reviews(&mut state, &asked).is_empty(),
        "first check"
    );
    assert_eq!(state.seen(URL, (APP, 1)).unwrap().reviewer, Some(true));
}

/// [`reminding`] all of `APP`'s !1 to !3 with the switch on.
fn reminding_my_reviews(now: i64) -> Reminding {
    Reminding {
        scope: NotifyScope::MyReviews,
        ..reminding(now, &[(APP, 1), (APP, 2), (APP, 3)])
    }
}

#[test]
fn being_asked_joins_the_other_news_and_beats_a_reminder() {
    let commented = vec![((APP, 1), discussed(&[(ADA, 300)], &[]))];
    let mut state = known(vec![bobs(1, false, &[])], commented);
    let pushed = vec![((APP, 1), discussed(&[(ADA, 300)], &[400]))];
    let poll = polled(vec![bobs(1, false, &[ADA])], pushed);
    assert_eq!(
        remind(&mut state, &poll, &reminding_my_reviews(200 + DAY)),
        [AlertKind::AskedToReview, AlertKind::ToRecheck]
    );
    assert_eq!(
        state.seen(URL, (APP, 1)).unwrap().reminded,
        200 + DAY,
        "the reminder counts as given"
    );
}

#[test]
fn a_reminder_left_out_is_not_given_and_comes_once_the_switch_is_off() {
    let mut state = known(vec![bobs(1, false, &[CAROL])], Vec::new());
    let poll = poll_bobs(false, &[CAROL]);
    let now = 200 + DAY;
    assert!(remind(&mut state, &poll, &reminding_my_reviews(now)).is_empty());
    let seen = state.seen(URL, (APP, 1)).unwrap();
    assert_eq!((seen.reminded, seen.reminder_unseen), (0, false));
    assert_eq!(
        remind(&mut state, &poll, &reminding(now, &[(APP, 1)])),
        [reminder_text(1)]
    );
}

#[test]
fn a_snooze_is_kept_while_its_merge_request_is_left_out() {
    let (mut state, poll, _) = reminded_once();
    let until = 200 + 3 * DAY;
    let snooze = ReminderChoice::Snooze {
        state: no_review_since(200),
        until,
    };
    assert!(choose(&mut state, snooze));
    let left_out = reminding_my_reviews(until);
    assert!(remind(&mut state, &poll, &left_out).is_empty());
    assert!(state.seen(URL, (APP, 1)).unwrap().snooze.is_some());
    assert_eq!(
        remind(&mut state, &poll, &reminding(until, &[(APP, 1)])),
        [reminder_text(3)],
        "it ended meanwhile"
    );
}

/// Merge request !1 by Bob, opened at 100, Ada its reviewer, with `notes`: a poll and what it
/// reminds of at `now`.
fn asked_of_ada(notes: &[(u64, i64)], now: i64) -> (Polled, Reminding) {
    let poll = polled(
        vec![bobs(1, false, &[ADA])],
        vec![((APP, 1), activity(notes))],
    );
    let reminders = poll_reminders(&poll, &Reminders::new());
    let reminding = Reminding {
        reminders,
        ..reminding(now, &[])
    };
    (poll, reminding)
}

#[test]
fn a_review_by_others_keeps_a_reviewers_repeat_snooze_and_stop() {
    let until = 100 + 4 * DAY;
    let snooze = ReminderChoice::Snooze {
        state: no_review_since(100),
        until,
    };
    let stop = ReminderChoice::Stop(no_review_since(100));
    let by_carol = |days: i64| {
        let text = format!("Reminder: not reviewed by you yet, ready for {days} d");
        vec![AlertKind::Reminder(text)]
    };
    for (choice, second_day, fourth_day) in [
        (ReminderChoice::Resume, by_carol(2), by_carol(4)),
        (snooze, Vec::new(), by_carol(4)),
        (stop, Vec::new(), Vec::new()),
    ] {
        let mut state = known(vec![bobs(1, false, &[ADA])], Vec::new());
        let remind_at = |state: &mut SeenState, notes: &[(u64, i64)], now| {
            let (poll, reminding) = asked_of_ada(notes, now);
            remind(state, &poll, &reminding)
        };
        let first = remind_at(&mut state, &[], 100 + DAY);
        assert_eq!(first, [reminder_text(1)]);
        choose(&mut state, choice);
        let carols = [(CAROL, 100 + DAY + 60)];
        let early = remind_at(&mut state, &carols, 100 + 2 * DAY - 1);
        assert!(early.is_empty(), "no fresh start");
        assert_eq!(remind_at(&mut state, &carols, 100 + 2 * DAY), second_day);
        assert_eq!(remind_at(&mut state, &carols, until), fourth_day);
    }
}

#[test]
fn a_projects_first_check_reminds_only_of_the_users_own_and_their_reviews() {
    let mut state = SeenState::default();
    let requests = vec![
        request(APP, 1, ADA, false),
        bobs(2, false, &[ADA]),
        bobs(3, false, &[CAROL]),
    ];
    let poll = polled(requests, Vec::new());
    let alerts = state.check(URL, &poll, &reminding_my_reviews(200 + DAY));
    let keys: Vec<Key> = alerts.iter().map(|alert| alert.key).collect();
    assert_eq!(keys, [(APP, 1), (APP, 2)]);
}

#[test]
fn a_draft_known_from_the_first_check_leaving_draft_is_new_until_opened() {
    let mut state = known(vec![request(APP, 1, BOB, true)], Vec::new());
    let ready = request(APP, 1, BOB, false);
    assert_eq!(
        check(&mut state, &polled(vec![ready.clone()], Vec::new())),
        [AlertKind::ReadyForReview]
    );
    assert!(is_new(&state, &ready, None), "the alert comes with its dot");
    state.mark_read(URL, (APP, 1), ready.updated);
    assert!(!is_new(&state, &ready, None));
}
