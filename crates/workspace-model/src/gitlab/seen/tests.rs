use super::*;
use crate::gitlab::merge_requests::Failure;
use crate::gitlab::projects::Project;
use crate::gitlab::review_state::{NoteTimes, ReviewState, Thread};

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
    }
}

fn request(project_id: u64, iid: u64, author_id: u64, draft: bool) -> MergeRequest {
    MergeRequest {
        project_id,
        project_path: format!("group/p{project_id}"),
        iid,
        title: format!("MR {iid}"),
        web_url: String::new(),
        author_id,
        author: format!("User {author_id}"),
        draft,
        created: 100,
        updated_at: String::new(),
        updated: 200,
        review: ReviewState::Unknown,
    }
}

/// Notes (author, time), one thread each.
fn activity(notes: &[(u64, i64)]) -> Activity {
    let threads = notes
        .iter()
        .map(|&(author_id, created)| Thread {
            resolvable: false,
            resolved: false,
            notes: vec![Note {
                author_id,
                author: format!("User {author_id}"),
                created,
            }],
        })
        .collect();
    Activity {
        threads,
        pushes: Vec::new(),
        marked_ready: None,
    }
}

/// A poll for Ada of project `APP` listing `requests`, with the activities read.
fn polled(requests: Vec<MergeRequest>, reviews: Vec<(Key, Activity)>) -> Polled {
    Polled {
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
        .check(URL, polled, &[APP, LIB])
        .into_iter()
        .map(|alert| alert.kind)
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
            .check("https://other.example.com", &polled, &[APP])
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
fn closed_merge_requests_and_unsubscribed_projects_go_and_failed_lists_stay() {
    let mut state = known(vec![request(APP, 1, BOB, false)], Vec::new());
    let lib = Polled {
        user_id: ADA,
        projects: vec![
            (project(APP), Err(Failure::Failed("down".to_owned()))),
            (project(LIB), Ok(vec![request(LIB, 5, BOB, false)])),
        ],
        reviews: Vec::new(),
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
    state.check(URL, &polled(Vec::new(), Vec::new()), &[APP]);
    assert!(state.seen(URL, (LIB, 5)).is_none(), "unsubscribed");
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
        kind,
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
    assert_eq!(summary_text(5), "5 merge requests have news");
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
        .check(URL, &polled(Vec::new(), Vec::new()), &[APP])
        .snapshot;
    let second = file.check(URL, &polled(vec![theirs.clone()], Vec::new()), &[APP]);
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
    assert!(!state.seen("u", (APP, 1)).unwrap().unopened);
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
    let changed = file.check(URL, &first, &[APP]);
    assert!(changed.result.is_empty() && changed.written.is_ok());
    assert!(file.load().unwrap().seen(URL, (APP, 1)).unwrap().draft);
    // Another instance recorded the merge request out of Draft (and alerted it).
    let mut other = file.load().unwrap();
    other.check(
        URL,
        &polled(vec![request(APP, 1, BOB, false)], Vec::new()),
        &[APP],
    );
    fs::write(&path, serde_json::to_string(&other).unwrap()).unwrap();
    let ready = polled(vec![request(APP, 1, BOB, false)], Vec::new());
    assert!(
        file.check(URL, &ready, &[APP]).result.is_empty(),
        "taken by the other instance"
    );
    file.mark_read(URL, (APP, 1), 700).written.unwrap();
    assert_eq!(file.load().unwrap().seen(URL, (APP, 1)).unwrap().read, 700);
    // A broken file is nothing seen: the project is recorded again, silently.
    fs::write(&path, "{not json").unwrap();
    assert!(file.check(URL, &ready, &[APP]).result.is_empty());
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
    let changed = file.check(URL, &first, &[APP]);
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
