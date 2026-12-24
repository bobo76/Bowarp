use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Mutex;

use gpui_kit::TestAppContext;
use workspace_model::FeatureSwitch;
use workspace_model::gitlab::TokenState;
use workspace_model::gitlab::approvals;
use workspace_model::gitlab::connection::{Headers, HttpOutcome};
use workspace_model::gitlab::merge_requests::CheckInterval;
use workspace_model::gitlab::pipelines;
use workspace_model::gitlab::review_state::ReviewState;
use workspace_model::gitlab::seen::AlertKind;

use super::*;
use crate::gitlab_connection::GitLabFetch;
use crate::gitlab_token::CredentialStore;
use crate::gitlab_token::tests::MemoryStore;

pub(super) const URL: &str = "https://gitlab.example.com";
const TOKEN: &str = "glpat-secret";
const USER: &str = r#"{"id":1,"username":"ada","name":"Ada"}"#;
pub(super) const FIVE_MINUTES: Duration = Duration::from_secs(300);

/// GitLab's answers by path (404 otherwise), changed as a test goes, and the paths asked.
#[derive(Clone, Default)]
pub(super) struct Server {
    replies: Arc<Mutex<HashMap<String, HttpOutcome>>>,
    requests: Arc<Mutex<Vec<String>>>,
}

impl Server {
    pub(super) fn reply(&self, path: &str, outcome: HttpOutcome) {
        self.replies
            .lock()
            .unwrap()
            .insert(path.to_owned(), outcome);
    }

    /// The paths asked since the last call, but the merge requests' discussions, versions,
    /// approvals and merge checks.
    fn take(&self) -> Vec<String> {
        self.take_all()
            .into_iter()
            .filter(|path| !path.contains("/merge_requests/"))
            .collect()
    }

    /// Every path asked since the last call.
    pub(super) fn take_all(&self) -> Vec<String> {
        std::mem::take(&mut *self.requests.lock().unwrap())
    }

    fn fetch(&self) -> Fetch {
        let server = self.clone();
        Arc::new(move |url, path, token| {
            assert_eq!((url, token), (URL, TOKEN));
            server.requests.lock().unwrap().push(path.to_owned());
            let replies = server.replies.lock().unwrap();
            replies.get(path).cloned().unwrap_or_else(|| status(404))
        })
    }
}

pub(super) fn status(status: u16) -> HttpOutcome {
    HttpOutcome::Answer {
        status,
        body: String::new(),
        headers: Headers::default(),
    }
}

pub(super) fn ok(body: &str) -> HttpOutcome {
    HttpOutcome::Answer {
        status: 200,
        body: body.to_owned(),
        headers: Headers::default(),
    }
}

pub(super) fn merge_request(iid: u64, author: u64, draft: bool) -> String {
    format!(
        r#"{{"iid":{iid},"title":"MR {iid}","web_url":"{URL}/g/a/-/merge_requests/{iid}",
            "author":{{"id":{author},"name":"User {author}"}},"draft":{draft},
            "created_at":"2026-12-01T10:00:00Z","updated_at":"2026-12-0{iid}T10:00:00Z"}}"#
    )
}

pub(super) fn list(requests: &[String]) -> HttpOutcome {
    ok(&format!("[{}]", requests.join(",")))
}

fn project(id: u64) -> Project {
    Project {
        id,
        path: format!("group/p{id}"),
        folder: None,
    }
}

pub(super) fn path(id: u64) -> String {
    merge_requests::list_path(id, 1)
}

/// The discussions, versions and approvals asked for merge request `iid` of project 3.
fn review_paths(iid: u64) -> [String; 3] {
    [
        review_state::discussions_path((3, iid), 1),
        review_state::versions_path((3, iid), 1),
        approvals::approvals_path((3, iid)),
    ]
}

/// Merge request `iid` of project 3 answers `discussions` and one push (its approvals: 404,
/// nobody).
fn reply_review(server: &Server, iid: u64, discussions: &str) {
    let [notes, versions, _] = review_paths(iid);
    server.reply(&notes, ok(discussions));
    server.reply(&versions, ok(r#"[{"created_at":"2026-12-01T10:00:00Z"}]"#));
}

/// Merge request `iid` of project 3's pipeline is `id`, with that status.
fn reply_pipeline(server: &Server, iid: u64, id: u64, status: &str) {
    let body = format!(r#"{{"iid":{iid},"head_pipeline":{{"id":{id},"status":"{status}"}}}}"#);
    server.reply(&pipelines::checks_path((3, iid)), ok(&body));
}

/// Bob's open thread on a merge request.
const BOB_THREAD: &str = r#"[{"notes":[{"author":{"id":2},"created_at":"2026-12-05T10:00:00Z",
    "system":false,"resolvable":true,"resolved":false}]}]"#;

/// Settings with `URL`, the switch on and `projects` subscribed; the token stored and read;
/// GitLab answering the user and an empty list for each project.
pub(super) fn setup(cx: &mut TestAppContext, projects: &[u64]) -> Server {
    setup_with_store(cx, projects).0
}

/// [`setup`], with the token's store too.
fn setup_with_store(cx: &mut TestAppContext, projects: &[u64]) -> (Server, Arc<MemoryStore>) {
    let store = Arc::new(MemoryStore::default());
    store.write(URL, TOKEN).unwrap();
    let server = Server::default();
    server.reply(connection::USER_PATH, ok(USER));
    for &id in projects {
        server.reply(&path(id), list(&[]));
    }
    cx.update(|cx| {
        settings_file::init_in_memory(cx);
        settings_file::update(cx, |settings| {
            settings.gitlab_url = URL.to_owned();
            for &id in projects {
                settings.gitlab_subscriptions.subscribe(URL, project(id));
            }
        });
        cx.set_global(GitLabTokens::with_store(store.clone()));
        cx.set_global(GitLabFetch(server.fetch()));
        gitlab_token::read_once(URL, cx);
    });
    cx.run_until_parked();
    (server, store)
}

pub(super) fn start_polling(cx: &mut TestAppContext) {
    cx.update(start);
    cx.run_until_parked();
}

pub(super) fn advance(cx: &mut TestAppContext, by: Duration) {
    cx.executor().advance_clock(by);
    cx.run_until_parked();
}

fn shown(cx: &mut TestAppContext) -> PollView {
    cx.update(|cx| view(cx))
}

fn update_settings(cx: &mut TestAppContext, change: impl FnOnce(&mut workspace_model::Settings)) {
    cx.update(|cx| settings_file::update(cx, change));
    cx.run_until_parked();
}

#[gpui::test]
fn nothing_is_polled_before_start_then_it_polls_at_once_and_every_interval(
    cx: &mut TestAppContext,
) {
    let server = setup(cx, &[3]);
    advance(cx, FIVE_MINUTES * 2);
    assert!(server.take().is_empty(), "not started");
    start_polling(cx);
    assert_eq!(server.take(), [connection::USER_PATH.to_owned(), path(3)]);
    let view = shown(cx);
    assert!(view.listed && !view.refreshing);
    assert!(view.updated.is_some());
    advance(cx, FIVE_MINUTES - Duration::from_secs(1));
    assert!(server.take().is_empty());
    advance(cx, Duration::from_secs(1));
    assert_eq!(server.take().len(), 2);
}

#[gpui::test]
fn lists_are_split_into_mine_and_to_review(cx: &mut TestAppContext) {
    let server = setup(cx, &[3, 4]);
    server.reply(
        &path(3),
        list(&[merge_request(1, 1, true), merge_request(2, 2, false)]),
    );
    server.reply(&path(4), list(&[merge_request(3, 2, true)]));
    start_polling(cx);
    let sections = shown(cx).sections;
    assert_eq!(sections.mine.len(), 1);
    assert!(sections.mine[0].draft);
    assert_eq!(sections.to_review[0].project_path, "group/p3");
    assert_eq!(sections.hidden_drafts, 1);
}

#[gpui::test]
fn every_page_of_a_long_list_is_read(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    let first = HttpOutcome::Answer {
        status: 200,
        body: format!("[{}]", merge_request(1, 2, false)),
        headers: Headers {
            next_page: Some("2".to_owned()),
            ..Headers::default()
        },
    };
    server.reply(&path(3), first);
    let second = merge_requests::list_path(3, 2);
    server.reply(&second, list(&[merge_request(2, 2, false)]));
    start_polling(cx);
    assert_eq!(server.take()[1..], [path(3), second]);
    assert_eq!(shown(cx).sections.to_review.len(), 2);
}

#[gpui::test]
fn no_polling_while_the_switch_is_off_or_nothing_is_subscribed(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    update_settings(cx, |settings| {
        settings.merge_requests_page = FeatureSwitch::new(false)
    });
    start_polling(cx);
    advance(cx, FIVE_MINUTES * 2);
    assert!(server.take().is_empty());
    update_settings(cx, |settings| {
        settings.merge_requests_page = FeatureSwitch::new(true)
    });
    assert_eq!(server.take().len(), 2, "on again: polled at once");
    update_settings(cx, |settings| settings.gitlab_subscriptions.remove(URL, 3));
    advance(cx, FIVE_MINUTES * 2);
    assert!(
        server.take().is_empty(),
        "the timer went with the last subscription"
    );
}

#[gpui::test]
fn a_new_subscription_polls_at_once_and_a_removed_one_leaves_the_lists(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    server.reply(&path(3), list(&[merge_request(1, 2, false)]));
    server.reply(&path(4), list(&[merge_request(2, 2, false)]));
    start_polling(cx);
    server.take();
    update_settings(cx, |settings| {
        settings.gitlab_subscriptions.subscribe(URL, project(4))
    });
    let mut asked = server.take();
    asked[1..].sort();
    assert_eq!(asked, [connection::USER_PATH.to_owned(), path(3), path(4)]);
    server.reply(&path(4), status(500));
    update_settings(cx, |settings| settings.gitlab_subscriptions.remove(URL, 3));
    let sections = shown(cx).sections;
    assert_eq!(
        sections.to_review.len(),
        1,
        "p4 failed: its last list stays"
    );
    assert_eq!(sections.to_review[0].project_id, 4);
}

/// Bob's merge request `iid` with the user among its reviewers.
fn for_the_user(iid: u64) -> String {
    let reviewers = r#""reviewers":[{"id":1,"name":"Ada"}],"draft""#;
    merge_request(iid, 2, false).replace(r#""draft""#, reviewers)
}

fn set_my_reviews_first(cx: &mut TestAppContext, on: bool) {
    update_settings(cx, |settings| settings.gitlab_my_reviews_first = on);
}

fn review_keys(cx: &mut TestAppContext) -> Vec<Key> {
    let sections = shown(cx).sections;
    let key = |request: &MergeRequest| (request.project_id, request.iid);
    sections.to_review.iter().map(key).collect()
}

#[gpui::test]
fn to_review_follows_my_reviews_first_at_once_without_a_poll(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    let requests = [merge_request(1, 2, false), for_the_user(2)];
    server.reply(&path(3), list(&requests));
    start_polling(cx);
    assert_eq!(review_keys(cx), [(3, 1), (3, 2)]);
    server.take_all();
    let changes = Rc::new(Cell::new(0));
    let counted = changes.clone();
    let _watch = cx.update(|cx| {
        cx.observe_global::<MergeRequestPoller>(move |_| counted.set(counted.get() + 1))
    });
    set_my_reviews_first(cx, true);
    assert_eq!(review_keys(cx), [(3, 2), (3, 1)]);
    assert_eq!(changes.get(), 1);
    update_settings(cx, |settings| settings.gitlab_show_reviewers = true);
    assert_eq!(changes.get(), 1, "another setting leaves the poller alone");
    set_my_reviews_first(cx, false);
    assert_eq!(review_keys(cx), [(3, 1), (3, 2)]);
    assert!(server.take_all().is_empty(), "nothing asked");
}

#[gpui::test]
fn my_reviews_first_holds_from_the_start_and_after_polls_and_unsubscribing(
    cx: &mut TestAppContext,
) {
    let server = setup(cx, &[3, 4, 5]);
    server.reply(&path(3), list(&[merge_request(1, 2, false)]));
    server.reply(&path(4), list(&[merge_request(1, 2, false)]));
    server.reply(
        &path(5),
        list(&[merge_request(1, 2, false), for_the_user(2)]),
    );
    set_my_reviews_first(cx, true);
    start_polling(cx);
    assert_eq!(review_keys(cx), [(5, 2), (5, 1), (3, 1), (4, 1)]);
    server.reply(
        &path(4),
        list(&[merge_request(1, 2, false), for_the_user(3)]),
    );
    advance(cx, FIVE_MINUTES);
    let polled = [(4, 3), (4, 1), (5, 2), (5, 1), (3, 1)];
    assert_eq!(review_keys(cx), polled);
    server.reply(connection::USER_PATH, status(500));
    update_settings(cx, |settings| settings.gitlab_subscriptions.remove(URL, 4));
    assert_eq!(
        review_keys(cx),
        [(5, 2), (5, 1), (3, 1)],
        "the last lists, as the poll failed"
    );
}

#[gpui::test]
fn a_new_interval_takes_effect_without_polling_at_once(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    start_polling(cx);
    server.take();
    update_settings(cx, |settings| {
        settings.gitlab_check_minutes = CheckInterval::new(1.0)
    });
    assert!(server.take().is_empty());
    advance(cx, Duration::from_secs(60));
    assert_eq!(server.take().len(), 2);
}

#[gpui::test]
fn a_failed_refresh_keeps_the_lists_under_a_banner(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    server.reply(&path(3), list(&[merge_request(1, 2, false)]));
    start_polling(cx);
    let updated = shown(cx).updated;
    server.reply(
        connection::USER_PATH,
        HttpOutcome::Failed("refused".to_owned()),
    );
    advance(cx, FIVE_MINUTES);
    let view = shown(cx);
    assert_eq!(view.sections.to_review.len(), 1);
    assert_eq!(view.updated, updated);
    let time = updated.unwrap();
    assert_eq!(
        view.banner,
        [format!(
            "Couldn't refresh: Unreachable: refused. Last updated {time}."
        )]
    );
    server.take();
    advance(cx, FIVE_MINUTES);
    assert_eq!(
        server.take().len(),
        1,
        "a network error is retried at the next interval"
    );
}

#[gpui::test]
fn a_rejected_token_stops_polling_until_a_refresh_or_a_new_token(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    server.reply(connection::USER_PATH, status(401));
    start_polling(cx);
    server.take();
    assert!(!shown(cx).banner.is_empty());
    advance(cx, FIVE_MINUTES * 3);
    assert!(server.take().is_empty());
    cx.update(refresh);
    assert!(shown(cx).refreshing);
    cx.run_until_parked();
    assert_eq!(server.take().len(), 1, "Retry asks again");
    server.reply(connection::USER_PATH, ok(USER));
    cx.update(|cx| gitlab_token::save(URL, TOKEN.to_owned(), cx));
    cx.run_until_parked();
    assert_eq!(server.take().len(), 2, "a saved token polls again");
    assert!(shown(cx).banner.is_empty());
}

#[gpui::test]
fn a_429_waits_for_its_retry_after(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    let limited = HttpOutcome::Answer {
        status: 429,
        body: String::new(),
        headers: Headers {
            retry_after: Some("600".to_owned()),
            ..Headers::default()
        },
    };
    server.reply(&path(3), limited);
    start_polling(cx);
    server.take();
    advance(cx, FIVE_MINUTES);
    assert!(
        server.take().is_empty(),
        "the interval is shorter than Retry-After"
    );
    advance(cx, FIVE_MINUTES);
    assert_eq!(server.take().len(), 2);
}

#[gpui::test]
fn a_new_interval_during_a_retry_keeps_the_retry(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    server.reply(connection::USER_PATH, status(401));
    start_polling(cx);
    server.take();
    cx.update(refresh);
    update_settings(cx, |settings| {
        settings.gitlab_check_minutes = CheckInterval::new(1.0)
    });
    assert_eq!(server.take().len(), 1, "the Retry still asks");
    advance(cx, BUSY_MINIMUM);
    assert!(!shown(cx).refreshing, "the busy state ends");
}

const ONE_MILLISECOND: Duration = Duration::from_millis(1);

/// A project listed once, then a refresh that failed at once: its busy state lingers.
fn fail_a_refresh(cx: &mut TestAppContext) -> Server {
    let server = setup(cx, &[3]);
    start_polling(cx);
    server.reply(
        connection::USER_PATH,
        HttpOutcome::Failed("refused".to_owned()),
    );
    server.take();
    cx.update(refresh);
    cx.run_until_parked();
    assert_eq!(server.take().len(), 1);
    server
}

#[gpui::test]
fn an_instant_failure_shows_at_once_and_stays_busy_for_the_minimum(cx: &mut TestAppContext) {
    let server = fail_a_refresh(cx);
    let view = shown(cx);
    assert!(view.refreshing);
    assert!(!view.banner.is_empty(), "the result does not wait");
    advance(cx, BUSY_MINIMUM - ONE_MILLISECOND);
    assert!(shown(cx).refreshing);
    advance(cx, ONE_MILLISECOND);
    assert!(!shown(cx).refreshing);
    advance(cx, FIVE_MINUTES - BUSY_MINIMUM);
    assert_eq!(server.take().len(), 1, "the timer counts from the result");
    assert!(!shown(cx).refreshing, "a timed poll never shows as busy");
}

#[gpui::test]
fn a_poll_that_ends_past_its_minimum_leaves_nothing_busy(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let now = cx.background_executor().now();
        let early = busy_after_poll(Some(now + ONE_MILLISECOND), cx);
        assert!(matches!(early, Busy::Lingering { .. }));
        assert!(matches!(busy_after_poll(Some(now), cx), Busy::Idle));
        assert!(matches!(busy_after_poll(None, cx), Busy::Idle));
    });
}

#[gpui::test]
fn a_refresh_while_busy_does_nothing(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    start_polling(cx);
    server.take();
    let changes = std::rc::Rc::new(std::cell::Cell::new(0));
    let counted = changes.clone();
    let _watch = cx.update(|cx| {
        cx.observe_global::<MergeRequestPoller>(move |_| counted.set(counted.get() + 1))
    });
    cx.update(refresh);
    cx.update(refresh);
    assert_eq!(changes.get(), 1, "the second one redraws nothing");
    cx.run_until_parked();
    assert_eq!(server.take().len(), 2, "one poll");
    cx.update(refresh);
    cx.run_until_parked();
    assert!(server.take().is_empty(), "still busy after the result");
    assert_eq!(changes.get(), 2, "the result");
    advance(cx, BUSY_MINIMUM);
    assert_eq!(changes.get(), 3, "the end of the busy state");
    cx.update(refresh);
    cx.run_until_parked();
    assert_eq!(server.take().len(), 2);
}

#[gpui::test]
fn a_refresh_during_the_first_poll_does_nothing(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    cx.update(|cx| {
        start(cx);
        assert!(view(cx).refreshing);
        refresh(cx);
    });
    cx.run_until_parked();
    assert_eq!(server.take().len(), 2);
    assert!(!shown(cx).refreshing, "the first poll has no minimum");
}

#[gpui::test]
fn a_new_interval_while_the_busy_state_lingers_polls_nothing(cx: &mut TestAppContext) {
    let server = fail_a_refresh(cx);
    update_settings(cx, |settings| {
        settings.gitlab_check_minutes = CheckInterval::new(1.0)
    });
    assert!(server.take().is_empty());
    assert!(shown(cx).refreshing);
    advance(cx, BUSY_MINIMUM);
    assert!(!shown(cx).refreshing);
    advance(cx, Duration::from_secs(60) - BUSY_MINIMUM);
    assert_eq!(server.take().len(), 1);
}

#[gpui::test]
fn a_new_interval_while_a_stopped_poller_lingers_stays_stopped(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    server.reply(connection::USER_PATH, status(401));
    start_polling(cx);
    cx.update(refresh);
    cx.run_until_parked();
    server.take();
    update_settings(cx, |settings| {
        settings.gitlab_check_minutes = CheckInterval::new(1.0)
    });
    advance(cx, FIVE_MINUTES);
    assert!(server.take().is_empty());
    assert!(!shown(cx).refreshing);
}

#[gpui::test]
fn stopping_or_another_url_ends_the_lingering_busy_state(cx: &mut TestAppContext) {
    fail_a_refresh(cx);
    update_settings(cx, |settings| {
        settings.merge_requests_page = FeatureSwitch::new(false)
    });
    assert!(!shown(cx).refreshing, "switched off");
    update_settings(cx, |settings| {
        settings.merge_requests_page = FeatureSwitch::new(true)
    });
    advance(cx, BUSY_MINIMUM);
    cx.update(refresh);
    cx.run_until_parked();
    assert!(shown(cx).refreshing);
    update_settings(cx, |settings| {
        settings.gitlab_url = "https://other.example.com".to_owned()
    });
    assert!(!shown(cx).refreshing, "another URL");
}

#[gpui::test]
fn an_old_minimum_never_ends_a_newer_refresh(cx: &mut TestAppContext) {
    fail_a_refresh(cx);
    advance(cx, BUSY_MINIMUM / 2);
    cx.update(|cx| gitlab_token::save(URL, TOKEN.to_owned(), cx));
    cx.run_until_parked();
    assert!(!shown(cx).refreshing, "a new token polls unseen");
    cx.update(refresh);
    cx.run_until_parked();
    advance(cx, BUSY_MINIMUM - ONE_MILLISECOND);
    assert!(shown(cx).refreshing, "the first refresh's timer is gone");
    advance(cx, ONE_MILLISECOND);
    assert!(!shown(cx).refreshing);
}

#[gpui::test]
fn no_project_is_asked_after_a_batch_hit_a_429(cx: &mut TestAppContext) {
    let projects: Vec<u64> = (1..=CONCURRENT_PROJECTS as u64 + 1).collect();
    let server = setup(cx, &projects);
    let limited = HttpOutcome::Answer {
        status: 429,
        body: String::new(),
        headers: Headers::default(),
    };
    server.reply(&path(1), limited);
    start_polling(cx);
    let asked = server.take();
    assert_eq!(asked.len(), 1 + CONCURRENT_PROJECTS);
    assert!(!asked.contains(&path(CONCURRENT_PROJECTS as u64 + 1)));
}

#[gpui::test]
fn another_url_drops_the_lists(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    server.reply(&path(3), list(&[merge_request(1, 2, false)]));
    start_polling(cx);
    assert!(shown(cx).listed);
    server.take();
    // A poll under way for the old URL is dropped, never applied.
    cx.update(refresh);
    update_settings(cx, |settings| {
        settings.gitlab_url = "https://other.example.com".to_owned()
    });
    let view = shown(cx);
    assert!(!view.listed && view.sections.is_empty() && view.updated.is_none());
    assert!(
        server.take().is_empty(),
        "no token for the other URL: no request"
    );
}

#[gpui::test]
fn review_states_are_read_only_for_merge_requests_that_changed(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    let lists = |second_updated: &str| {
        let changed = merge_request(2, 2, false).replace("2026-12-02T10:00:00Z", second_updated);
        list(&[
            merge_request(1, 1, false),
            changed,
            merge_request(3, 2, true),
        ])
    };
    server.reply(&path(3), lists("2026-12-02T10:00:00Z"));
    reply_review(&server, 1, BOB_THREAD);
    reply_review(&server, 2, "[]");
    start_polling(cx);
    let mut asked = server.take_all()[2..].to_vec();
    asked.sort();
    let mut expected = [review_paths(1), review_paths(2)].concat();
    expected.push(pipelines::checks_path((3, 1)));
    expected.sort();
    assert_eq!(
        asked, expected,
        "both, not the hidden Draft (3); the pipeline of mine"
    );
    let sections = shown(cx).sections;
    assert_eq!(sections.mine[0].review, ReviewState::ThreadsToAddress(1));
    assert_eq!(sections.to_review[0].review, ReviewState::WaitingForReview);
    advance(cx, FIVE_MINUTES);
    assert_eq!(
        server.take_all()[2..],
        [&review_paths(1)[..], &[pipelines::checks_path((3, 1))]].concat(),
        "nothing changed: only my own merge request (1) is read again"
    );
    server.reply(&path(3), lists("2026-12-09T10:00:00Z"));
    advance(cx, FIVE_MINUTES);
    let mut asked = server.take_all()[2..].to_vec();
    asked.sort();
    assert_eq!(asked, expected, "mine, and the one that changed");
}

/// Ada (the user) and Carol approved.
const APPROVED: &str = r#"{"approved_by":[{"user":{"id":1,"name":"Ada","username":"ada"}},
    {"user":{"id":3,"name":"Carol","username":"carol"}}]}"#;

#[gpui::test]
fn approvals_are_read_with_the_review_and_kept_when_a_read_fails(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    server.reply(&path(3), list(&[merge_request(2, 2, false)]));
    reply_review(&server, 2, "[]");
    let [notes, _, approved] = review_paths(2);
    server.reply(&approved, ok(APPROVED));
    start_polling(cx);
    let approval = |cx: &mut TestAppContext| shown(cx).sections.to_review[0].approval.clone();
    let read = approval(cx).expect("approved");
    assert_eq!(read.text, "Approved by you and 1");
    assert_eq!(read.tooltip, "Approved by you and Carol");
    assert_eq!(
        shown(cx).sections.to_review[0].review,
        ReviewState::ApprovedByYou
    );
    server.reply(
        &path(3),
        list(&[merge_request(2, 2, false).replace("-02T", "-09T")]),
    );
    server.reply(&notes, status(500));
    advance(cx, FIVE_MINUTES);
    assert_eq!(
        approval(cx),
        Some(read),
        "a failed read keeps the approvers"
    );
    server.reply(&notes, ok("[]"));
    server.reply(&approved, ok(r#"{"approved_by":[]}"#));
    advance(cx, FIVE_MINUTES);
    assert_eq!(approval(cx), None, "approvals withdrawn");
}

#[gpui::test]
fn a_failed_review_read_leaves_the_state_unknown_and_is_read_again(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    server.reply(&path(3), list(&[merge_request(1, 2, false)]));
    start_polling(cx);
    let view = shown(cx);
    assert_eq!(view.sections.to_review[0].review, ReviewState::Unknown);
    assert!(
        view.banner.is_empty(),
        "the list still shows, with no banner"
    );
    server.take_all();
    reply_review(&server, 1, "[]");
    advance(cx, FIVE_MINUTES);
    assert_eq!(server.take_all()[2..], review_paths(1));
    let state = shown(cx).sections.to_review[0].review;
    assert_eq!(state, ReviewState::WaitingForReview);
}

#[gpui::test]
fn a_429_on_a_review_read_stops_the_reads_and_waits(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    let requests: Vec<String> = (1..=CONCURRENT_REVIEWS as u64 + 1)
        .map(|iid| merge_request(iid, 2, false))
        .collect();
    server.reply(&path(3), list(&requests));
    for iid in 2..=CONCURRENT_REVIEWS as u64 + 1 {
        reply_review(&server, iid, "[]");
    }
    server.reply(&review_paths(1)[0], limited());
    start_polling(cx);
    let asked = server.take_all();
    let last = review_paths(CONCURRENT_REVIEWS as u64 + 1);
    assert!(!asked.contains(&last[0]), "the next batch is not asked");
    advance(cx, FIVE_MINUTES);
    assert!(
        server.take_all().is_empty(),
        "Retry-After is longer than the interval"
    );
}

/// GitLab's tokens as at launch: stored, not read yet.
fn unread_token(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let store = Arc::new(MemoryStore::default());
        store.write(URL, TOKEN).unwrap();
        cx.set_global(GitLabTokens::with_store(store));
    });
}

fn token_state(cx: &mut TestAppContext) -> TokenState {
    cx.update(|cx| gitlab_token::token_state(URL, cx))
}

#[gpui::test]
fn start_reads_the_token_while_the_switch_is_on_and_a_project_is_subscribed(
    cx: &mut TestAppContext,
) {
    let server = setup(cx, &[3]);
    unread_token(cx);
    update_settings(cx, |settings| {
        settings.merge_requests_page = FeatureSwitch::new(false);
    });
    start_polling(cx);
    assert_eq!(token_state(cx), TokenState::Unread, "the switch is off");
    update_settings(cx, |settings| {
        settings.merge_requests_page = FeatureSwitch::new(true);
    });
    assert_eq!(token_state(cx), TokenState::Stored);
    assert_eq!(server.take(), [connection::USER_PATH.to_owned(), path(3)]);
}

/// Bob's comment, with his name.
const BOB_COMMENT: &str = r#"[{"notes":[{"author":{"id":2,"name":"Bob"},
    "created_at":"2026-12-05T10:00:00Z","system":false}]}]"#;

pub(super) fn seen_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("agentws-poller-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn raised(cx: &mut TestAppContext) -> (u64, Vec<(Key, AlertKind)>) {
    let (polls, alerts) = cx.update(|cx| alerts(cx));
    let news = |alert: &Alert| -> Vec<(Key, AlertKind)> {
        let kinds = alert.news.iter().cloned();
        kinds.map(|kind| (alert.key, kind)).collect()
    };
    (polls, alerts.iter().flat_map(news).collect())
}

#[gpui::test]
fn polls_raise_alerts_against_the_seen_file(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    let dir = seen_dir("alerts");
    let file = dir.join("merge_requests.json");
    cx.update(|cx| use_seen_file(SeenFile::new(file.clone()), cx));
    server.reply(&path(3), list(&[merge_request(1, 2, false)]));
    start_polling(cx);
    assert_eq!(
        raised(cx),
        (0, Vec::new()),
        "a new project is recorded silently"
    );
    assert!(file.is_file());

    let opened = [merge_request(1, 2, false), merge_request(2, 2, false)];
    let with_mine = [opened.as_slice(), &[merge_request(3, 1, false)]].concat();
    server.reply(&path(3), list(&with_mine));
    advance(cx, FIVE_MINUTES);
    let opened = AlertKind::Opened {
        author: "User 2".to_owned(),
    };
    assert_eq!(
        raised(cx),
        (1, vec![((3, 2), opened)]),
        "not the user's own"
    );

    reply_review(&server, 3, BOB_COMMENT);
    advance(cx, FIVE_MINUTES);
    let commented = AlertKind::Commented {
        name: "Bob".to_owned(),
    };
    assert_eq!(raised(cx), (2, vec![((3, 3), commented)]));
    advance(cx, FIVE_MINUTES);
    assert_eq!(raised(cx).0, 2, "nothing new");
    let _ = std::fs::remove_dir_all(&dir);
}

fn count(cx: &mut TestAppContext) -> usize {
    cx.update(|cx| new_count(cx))
}

#[gpui::test]
fn the_new_count_follows_polls_and_merge_requests_opened(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    let dir = seen_dir("count");
    cx.update(|cx| use_seen_file(SeenFile::new(dir.join("merge_requests.json")), cx));
    server.reply(&path(3), list(&[merge_request(1, 2, false)]));
    start_polling(cx);
    assert_eq!(count(cx), 0, "nothing is new at first sight");

    let requests = [1, 2].map(|iid| merge_request(iid, 2, false));
    let with_mine = [requests.as_slice(), &[merge_request(3, 1, false)]].concat();
    server.reply(&path(3), list(&with_mine));
    reply_review(&server, 3, BOB_COMMENT);
    advance(cx, FIVE_MINUTES);
    assert_eq!(
        count(cx),
        2,
        "Bob's new merge request, Bob's comment on the user's"
    );

    let [notes, ..] = review_paths(3);
    server.reply(&notes, status(500));
    advance(cx, FIVE_MINUTES);
    assert_eq!(count(cx), 2, "a failed read keeps the notes last read");

    let day = |day: u32| merge_requests::seconds(&format!("2026-12-0{day}T10:00:00Z"));
    cx.update(|cx| mark_read((3, 2), day(2), cx));
    cx.run_until_parked();
    assert_eq!(count(cx), 1, "opened");
    cx.update(|cx| mark_read((3, 3), day(5), cx));
    cx.run_until_parked();
    assert_eq!(count(cx), 0, "read up to the comment");
    reply_review(&server, 3, BOB_COMMENT);
    advance(cx, FIVE_MINUTES);
    assert_eq!(count(cx), 0, "the next poll agrees");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Ada's comment on a merge request.
const ADA_COMMENT: &str = r#"[{"notes":[{"author":{"id":1,"name":"Ada"},
    "created_at":"2026-12-05T10:00:00Z","system":false}]}]"#;

#[gpui::test]
fn a_push_after_the_users_comment_alerts_and_counts_until_read(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    let dir = seen_dir("recheck");
    cx.update(|cx| use_seen_file(SeenFile::new(dir.join("merge_requests.json")), cx));
    server.reply(&path(3), list(&[merge_request(1, 2, false)]));
    reply_review(&server, 1, ADA_COMMENT);
    start_polling(cx);
    assert_eq!((raised(cx).0, count(cx)), (0, 0));

    let pushed = merge_request(1, 2, false).replace("-01T10:00:00Z\"}", "-06T10:00:00Z\"}");
    server.reply(&path(3), list(&[pushed]));
    let [_, versions, _] = review_paths(1);
    server.reply(&versions, ok(r#"[{"created_at":"2026-12-06T10:00:00Z"}]"#));
    advance(cx, FIVE_MINUTES);
    assert_eq!(raised(cx), (1, vec![((3, 1), AlertKind::ToRecheck)]));
    assert_eq!(count(cx), 1);
    advance(cx, FIVE_MINUTES);
    assert_eq!((raised(cx).0, count(cx)), (1, 1), "once, until read");

    let day = merge_requests::seconds("2026-12-06T10:00:00Z");
    cx.update(|cx| mark_read((3, 1), day, cx));
    cx.run_until_parked();
    assert_eq!(count(cx), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Ada's thread on a merge request, open.
const ADA_THREAD: &str = r#"[{"notes":[{"author":{"id":1,"name":"Ada"},
    "created_at":"2026-12-05T10:00:00Z","system":false,"resolvable":true,"resolved":false}]}]"#;

/// Ada's thread, resolved by Bob.
const ADA_THREAD_RESOLVED: &str = r#"[{"notes":[{"author":{"id":1,"name":"Ada"},
    "created_at":"2026-12-05T10:00:00Z","system":false,"resolvable":true,"resolved":true,
    "resolved_by":{"id":2,"name":"Bob"},"resolved_at":"2026-12-06T10:00:00Z"}]}]"#;

#[gpui::test]
fn the_users_thread_resolved_alerts_though_the_update_time_stayed(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    let dir = seen_dir("dealt-with");
    cx.update(|cx| use_seen_file(SeenFile::new(dir.join("merge_requests.json")), cx));
    server.reply(&path(3), list(&[merge_request(1, 2, false)]));
    reply_review(&server, 1, ADA_THREAD);
    start_polling(cx);
    assert_eq!((raised(cx).0, count(cx)), (0, 0));
    server.take_all();
    advance(cx, FIVE_MINUTES);
    assert_eq!(
        server.take_all()[2..],
        review_paths(1),
        "read again while open"
    );

    reply_review(&server, 1, ADA_THREAD_RESOLVED);
    advance(cx, FIVE_MINUTES);
    let news = vec![((3, 1), AlertKind::ThreadsDealtWith(1))];
    assert_eq!((raised(cx), count(cx)), ((1, news), 1));
    let state = shown(cx).sections.to_review[0].review;
    assert_eq!(state, ReviewState::ToRecheck);
    server.take_all();
    advance(cx, FIVE_MINUTES);
    assert_eq!(server.take_all().len(), 2, "then only the user and list");
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn a_poll_where_only_the_count_of_resolved_threads_changed_lists_it(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    server.reply(&path(3), list(&[merge_request(1, 2, false)]));
    let one = |thread: &str| thread[1..thread.len() - 1].to_owned();
    let (open, resolved) = (one(ADA_THREAD), one(ADA_THREAD_RESOLVED));
    let shown_count = |cx: &mut TestAppContext| {
        let request = shown(cx).sections.to_review[0].clone();
        let count = request.resolved_threads.map(|threads| threads.text());
        (request.review, count.unwrap_or_default())
    };
    reply_review(&server, 1, &format!("[{open},{open}]"));
    start_polling(cx);
    let waiting = ReviewState::WaitingOnAuthor;
    assert_eq!(shown_count(cx), (waiting, "0 of 2 resolved".to_owned()));
    reply_review(&server, 1, &format!("[{open},{resolved}]"));
    advance(cx, FIVE_MINUTES);
    assert_eq!(shown_count(cx), (waiting, "1 of 2 resolved".to_owned()));
}

/// Bob's thread, resolved by Bob, on a merge request Carol approved.
const RESOLVED_THREAD: &str = r#"[{"notes":[{"author":{"id":2},
    "created_at":"2026-12-05T10:00:00Z","system":false,"resolvable":true,"resolved":true,
    "resolved_by":{"id":2,"name":"Bob"},"resolved_at":"2026-12-06T10:00:00Z"}]}]"#;

#[gpui::test]
fn an_approval_and_the_last_thread_resolved_make_one_alert(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    let dir = seen_dir("approved");
    cx.update(|cx| use_seen_file(SeenFile::new(dir.join("merge_requests.json")), cx));
    server.reply(&path(3), list(&[merge_request(1, 1, false)]));
    reply_review(&server, 1, BOB_THREAD);
    update_settings(cx, |settings| {
        settings.gitlab_reminders = FeatureSwitch::new(false)
    });
    start_polling(cx);
    assert_eq!(raised(cx).0, 0, "recorded silently");

    reply_review(&server, 1, RESOLVED_THREAD);
    server.reply(&review_paths(1)[2], ok(APPROVED));
    advance(cx, FIVE_MINUTES);
    let (polls, alerts) = cx.update(|cx| alerts(cx));
    let texts: Vec<String> = alerts.iter().map(Alert::text).collect();
    assert_eq!(polls, 1);
    assert_eq!(texts, ["group/p3 !1 · Approved by Carol · No open threads"]);
    assert_eq!(count(cx), 0, "neither sets the dot");
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn a_failed_pipeline_alerts_and_counts_even_when_the_review_read_fails(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    let dir = seen_dir("pipeline");
    cx.update(|cx| use_seen_file(SeenFile::new(dir.join("merge_requests.json")), cx));
    server.reply(&path(3), list(&[merge_request(1, 1, true)]));
    reply_review(&server, 1, "[]");
    reply_pipeline(&server, 1, 31, "running");
    start_polling(cx);
    assert_eq!((raised(cx).0, count(cx)), (0, 0));

    let [notes, ..] = review_paths(1);
    server.reply(&notes, status(500));
    reply_pipeline(&server, 1, 31, "failed");
    advance(cx, FIVE_MINUTES);
    let failed = |polls| (polls, vec![((3, 1), AlertKind::PipelineFailed)]);
    assert_eq!((raised(cx), count(cx)), (failed(1), 1));

    server.reply(&notes, ok("[]"));
    advance(cx, FIVE_MINUTES);
    server.reply(&pipelines::checks_path((3, 1)), status(500));
    advance(cx, FIVE_MINUTES);
    let view = shown(cx);
    assert_eq!((raised(cx).0, count(cx)), (1, 1), "once, until read");
    assert_eq!(view.sections.mine[0].review, ReviewState::WaitingForReview);
    assert!(
        view.banner.is_empty(),
        "a failed pipeline read shows nothing"
    );
    reply_pipeline(&server, 1, 32, "failed");
    advance(cx, FIVE_MINUTES);
    assert_eq!(raised(cx), failed(2), "the next pipeline");
    let _ = std::fs::remove_dir_all(&dir);
}

pub(super) fn limited() -> HttpOutcome {
    HttpOutcome::Answer {
        status: 429,
        body: String::new(),
        headers: Headers {
            retry_after: Some("600".to_owned()),
            ..Headers::default()
        },
    }
}

#[gpui::test]
fn becoming_ready_to_merge_alerts_counts_and_shows_on_the_row(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    let dir = seen_dir("ready");
    cx.update(|cx| use_seen_file(SeenFile::new(dir.join("merge_requests.json")), cx));
    server.reply(&path(3), list(&[merge_request(1, 1, false)]));
    reply_review(&server, 1, "[]");
    server.reply(&review_paths(1)[2], ok(r#"{"approvals_left":1}"#));
    let reply = |status: &str| {
        let body = format!(r#"{{"detailed_merge_status":"{status}","has_conflicts":false}}"#);
        server.reply(&pipelines::checks_path((3, 1)), ok(&body));
    };
    let words = |cx: &mut TestAppContext| {
        let merge = shown(cx).sections.mine[0].merge.clone();
        merge.map(|merge| merge.text.clone())
    };
    reply("not_approved");
    start_polling(cx);
    assert_eq!(words(cx).as_deref(), Some("1 approval missing"));
    assert_eq!((raised(cx).0, count(cx)), (0, 0));
    reply("mergeable");
    advance(cx, FIVE_MINUTES);
    assert_eq!(words(cx).as_deref(), Some("Ready to merge"));
    let ready = (1, vec![((3, 1), AlertKind::ReadyToMerge)]);
    assert_eq!((raised(cx), count(cx)), (ready, 1));
    reply("unchecked");
    advance(cx, FIVE_MINUTES);
    reply("mergeable");
    advance(cx, FIVE_MINUTES);
    assert_eq!(words(cx).as_deref(), Some("Ready to merge"));
    assert_eq!((raised(cx).0, count(cx)), (1, 1), "once");
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn a_429_on_a_pipeline_waits_and_one_on_a_review_asks_no_pipeline(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    server.reply(&path(3), list(&[merge_request(1, 1, false)]));
    reply_review(&server, 1, "[]");
    let pipeline = pipelines::checks_path((3, 1));
    server.reply(&pipeline, limited());
    start_polling(cx);
    assert!(server.take_all().contains(&pipeline));
    advance(cx, FIVE_MINUTES);
    assert!(server.take_all().is_empty(), "Retry-After is longer");
    server.reply(&review_paths(1)[0], limited());
    advance(cx, FIVE_MINUTES);
    let asked = server.take_all();
    assert!(asked.contains(&review_paths(1)[0]));
    assert!(!asked.contains(&pipeline));
}

fn kept_version(cx: &mut TestAppContext) -> Option<u64> {
    cx.update(|cx| {
        let poller = cx.global::<MergeRequestPoller>();
        poller.seen_state.as_ref().map(|kept| kept.version)
    })
}

#[gpui::test]
fn a_mark_that_leaves_the_count_is_still_kept(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    let dir = seen_dir("mark-kept");
    cx.update(|cx| use_seen_file(SeenFile::new(dir.join("merge_requests.json")), cx));
    server.reply(&path(3), list(&[merge_request(1, 2, false)]));
    start_polling(cx);
    let before = kept_version(cx);
    let day = merge_requests::seconds("2026-12-09T10:00:00Z");
    cx.update(|cx| mark_read((3, 1), day, cx));
    cx.run_until_parked();
    assert_eq!(count(cx), 0);
    assert!(kept_version(cx) > before, "the newer state is kept");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_older_snapshot_never_replaces_a_newer_one() {
    let mut poller = MergeRequestPoller::default();
    let snapshot = |version| Snapshot {
        version,
        state: SeenState::default(),
    };
    poller.take_seen(Some(snapshot(2)));
    poller.take_seen(Some(snapshot(1)));
    assert_eq!(poller.seen_state.map(|kept| kept.version), Some(2));
}

#[gpui::test]
fn without_a_seen_file_nothing_alerts(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    start_polling(cx);
    server.reply(&path(3), list(&[merge_request(1, 2, false)]));
    advance(cx, FIVE_MINUTES);
    assert_eq!(shown(cx).sections.to_review.len(), 1);
    assert_eq!(raised(cx), (0, Vec::new()));
}

fn reminder_keys(cx: &mut TestAppContext) -> Vec<Key> {
    shown(cx).reminder_keys.iter().copied().collect()
}

#[gpui::test]
fn polls_remind_of_stuck_merge_requests_and_count_them_until_seen(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    let dir = seen_dir("reminders");
    cx.update(|cx| use_seen_file(SeenFile::new(dir.join("merge_requests.json")), cx));
    server.reply(&path(3), list(&[merge_request(1, 2, false)]));
    reply_review(&server, 1, "[]");
    start_polling(cx);
    let (polls, raised_now) = raised(cx);
    assert_eq!(polls, 1, "a project's first sight reminds of what is stuck");
    let [((3, 1), AlertKind::Reminder(text))] = raised_now.as_slice() else {
        panic!("one reminder: {raised_now:?}");
    };
    assert!(text.starts_with("Reminder: no review yet, ready for "));
    assert_eq!((count(cx), reminder_keys(cx)), (1, vec![(3, 1)]));

    update_settings(cx, |settings| {
        settings.gitlab_reminders = FeatureSwitch::new(false)
    });
    assert_eq!(count(cx), 0, "no clock while reminders are off");
    update_settings(cx, |settings| {
        settings.gitlab_reminders = FeatureSwitch::new(true)
    });
    assert_eq!(count(cx), 1);

    let day = merge_requests::seconds("2026-12-01T10:00:00Z");
    cx.update(|cx| mark_read((3, 1), day, cx));
    cx.run_until_parked();
    assert_eq!((count(cx), reminder_keys(cx)), (0, Vec::new()), "seen");
    advance(cx, FIVE_MINUTES);
    assert_eq!(raised(cx).0, 1, "not again before the repeat delay");
    assert_eq!(count(cx), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

fn holds(cx: &mut TestAppContext) -> Vec<(Key, ReminderHold)> {
    shown(cx)
        .reminder_holds
        .iter()
        .map(|(key, hold)| (*key, *hold))
        .collect()
}

#[gpui::test]
fn a_snooze_takes_a_reminder_out_of_the_count_at_once(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    let dir = seen_dir("snooze");
    cx.update(|cx| use_seen_file(SeenFile::new(dir.join("merge_requests.json")), cx));
    server.reply(&path(3), list(&[merge_request(1, 2, false)]));
    reply_review(&server, 1, "[]");
    start_polling(cx);
    assert_eq!(
        (count(cx), holds(cx)),
        (1, vec![((3, 1), ReminderHold::Active)])
    );
    cx.update(|cx| snooze((3, 1), 24, cx));
    cx.run_until_parked();
    let [((3, 1), ReminderHold::Snoozed { until })] = holds(cx)[..] else {
        panic!("snoozed: {:?}", holds(cx));
    };
    assert!(until > jiff::Timestamp::now().as_second() + 23 * 3600);
    assert_eq!((count(cx), reminder_keys(cx)), (0, Vec::new()));
    advance(cx, FIVE_MINUTES);
    assert_eq!(raised(cx).0, 1, "no reminder while snoozed");
    update_settings(cx, |settings| {
        settings.gitlab_reminders = FeatureSwitch::new(false)
    });
    assert!(
        holds(cx).is_empty(),
        "nothing to offer while reminders are off"
    );
    update_settings(cx, |settings| {
        settings.gitlab_reminders = FeatureSwitch::new(true)
    });
    cx.update(|cx| resume_reminders((3, 1), cx));
    cx.run_until_parked();
    assert_eq!(holds(cx), [((3, 1), ReminderHold::Active)]);
    assert_eq!(count(cx), 0, "resuming waits for the next check");
    let _ = std::fs::remove_dir_all(&dir);
}

fn set_notify_my_reviews_only(cx: &mut TestAppContext, on: bool) {
    update_settings(cx, |settings| settings.gitlab_notify_my_reviews_only = on);
}

#[gpui::test]
fn with_notify_my_reviews_only_alerts_come_only_for_the_users_reviews(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    let dir = seen_dir("notify-scope");
    cx.update(|cx| use_seen_file(SeenFile::new(dir.join("merge_requests.json")), cx));
    update_settings(cx, |settings| {
        settings.gitlab_reminders = FeatureSwitch::new(false);
        settings.gitlab_notify_my_reviews_only = true;
    });
    let bobs = |iid| merge_request(iid, 2, false);
    server.reply(&path(3), list(&[bobs(1)]));
    start_polling(cx);

    server.reply(&path(3), list(&[bobs(1), bobs(2)]));
    advance(cx, FIVE_MINUTES);
    assert_eq!((raised(cx).0, count(cx)), (0, 1), "a dot, no toast");

    server.reply(&path(3), list(&[for_the_user(1), bobs(2), for_the_user(3)]));
    advance(cx, FIVE_MINUTES);
    let opened = AlertKind::Opened {
        author: "User 2".to_owned(),
    };
    let news = vec![((3, 1), AlertKind::AskedToReview), ((3, 3), opened)];
    assert_eq!((raised(cx), count(cx)), ((1, news), 2));

    set_notify_my_reviews_only(cx, false);
    advance(cx, FIVE_MINUTES);
    assert_eq!(raised(cx).0, 1, "off: nothing old comes out");
    let _ = std::fs::remove_dir_all(&dir);
}

fn set_ignored(cx: &mut TestAppContext, usernames: &str) {
    update_settings(cx, |settings| {
        settings.gitlab_ignore_comments_from = usernames.to_owned();
    });
}

#[gpui::test]
fn ignoring_a_user_reads_every_merge_request_again_at_once(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    update_settings(cx, |settings| {
        settings.gitlab_reminders = FeatureSwitch::new(false);
    });
    let dir = seen_dir("ignored");
    cx.update(|cx| use_seen_file(SeenFile::new(dir.join("merge_requests.json")), cx));
    let requests = [merge_request(1, 1, false), merge_request(2, 2, false)];
    server.reply(&path(3), list(&requests));
    let bot = r#"{"id":9,"username":"sonarqube"}"#;
    let thread = BOB_THREAD.replace(r#"{"id":2}"#, bot);
    reply_review(&server, 1, &thread);
    reply_review(&server, 2, &thread);
    start_polling(cx);
    let states = |cx: &mut TestAppContext| -> Vec<ReviewState> {
        let sections = shown(cx).sections;
        sections.requests().map(|request| request.review).collect()
    };
    let counted = [
        ReviewState::ThreadsToAddress(1),
        ReviewState::ReviewedByOthers,
    ];
    assert_eq!(states(cx), counted);
    server.take_all();

    set_ignored(cx, "SonarQube");
    let asked = server.take_all();
    for path in [review_paths(1), review_paths(2)].concat() {
        assert!(asked.contains(&path), "{path} is read again, unchanged");
    }
    assert_eq!(states(cx), [ReviewState::WaitingForReview; 2]);
    set_ignored(cx, " @sonarqube,");
    assert!(server.take_all().is_empty(), "the same users: no poll");

    set_ignored(cx, "");
    assert_eq!(states(cx), counted);
    assert_eq!(raised(cx).0, 0, "no old toast");
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn users_ignored_while_the_page_is_off_apply_once_it_is_on(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    server.reply(&path(3), list(&[merge_request(2, 2, false)]));
    reply_review(
        &server,
        2,
        &BOB_THREAD.replace(r#""id":2"#, r#""id":9,"username":"ci""#),
    );
    start_polling(cx);
    let state = |cx: &mut TestAppContext| shown(cx).sections.to_review[0].review;
    assert_eq!(state(cx), ReviewState::ReviewedByOthers);
    let switch = |cx: &mut TestAppContext, on| {
        update_settings(cx, |settings| {
            settings.merge_requests_page = FeatureSwitch::new(on);
        });
    };
    switch(cx, false);
    set_ignored(cx, "ci");
    switch(cx, true);
    assert_eq!(state(cx), ReviewState::WaitingForReview);
}

#[gpui::test]
fn clocks_follow_notify_my_reviews_only_at_once_without_a_poll(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    let dir = seen_dir("notify-clocks");
    cx.update(|cx| use_seen_file(SeenFile::new(dir.join("merge_requests.json")), cx));
    let requests = [merge_request(1, 2, false), for_the_user(2)];
    server.reply(&path(3), list(&requests));
    reply_review(&server, 1, "[]");
    reply_review(&server, 2, "[]");
    set_notify_my_reviews_only(cx, true);
    start_polling(cx);
    assert_eq!(raised(cx).1.len(), 1, "the user's review alone");
    assert_eq!((count(cx), reminder_keys(cx)), (1, vec![(3, 2)]));
    set_notify_my_reviews_only(cx, false);
    assert_eq!(reminder_keys(cx), [(3, 2)], "the other was never given");
    advance(cx, FIVE_MINUTES);
    let (polls, given) = raised(cx);
    assert_eq!((polls, given[0].0), (2, (3, 1)), "due once off");
    assert_eq!(reminder_keys(cx), [(3, 1), (3, 2)]);

    cx.update(|cx| snooze((3, 2), 24, cx));
    cx.run_until_parked();
    server.take_all();
    let changes = Rc::new(Cell::new(0));
    let counted = changes.clone();
    let _watch = cx.update(|cx| {
        cx.observe_global::<MergeRequestPoller>(move |_| counted.set(counted.get() + 1))
    });
    let before = holds(cx);
    assert_eq!(before.len(), 2);
    set_notify_my_reviews_only(cx, true);
    assert_eq!((count(cx), reminder_keys(cx)), (0, Vec::new()));
    assert_eq!(holds(cx), before[1..], "the snooze of the user's review");
    update_settings(cx, |settings| settings.gitlab_show_reviewers = true);
    assert_eq!(changes.get(), 1, "another setting leaves the poller alone");
    set_notify_my_reviews_only(cx, false);
    assert_eq!((count(cx), reminder_keys(cx)), (1, vec![(3, 1)]));
    assert_eq!(holds(cx), before);
    assert!(server.take_all().is_empty(), "nothing asked");
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn polling_goes_on_after_a_token_read_that_failed(cx: &mut TestAppContext) {
    let (server, store) = setup_with_store(cx, &[3]);
    start_polling(cx);
    server.take();
    store.set_broken(Some("locked"));
    advance(cx, FIVE_MINUTES);
    assert!(server.take().is_empty(), "nothing to ask with");
    assert!(shown(cx).banner[0].contains("locked"));
    store.set_broken(None);
    advance(cx, FIVE_MINUTES);
    assert_eq!(server.take().len(), 2, "tried again at the next interval");
    assert!(shown(cx).banner.is_empty());
}

/// Bob's new merge request in project 3, counted: the state kept in the returned folder.
fn count_one(cx: &mut TestAppContext, server: &Server, name: &str) -> std::path::PathBuf {
    let dir = seen_dir(name);
    cx.update(|cx| use_seen_file(SeenFile::new(dir.join("merge_requests.json")), cx));
    start_polling(cx);
    server.reply(&path(3), list(&[merge_request(1, 2, false)]));
    advance(cx, FIVE_MINUTES);
    assert_eq!(count(cx), 1);
    dir
}

fn subscribe_to(cx: &mut TestAppContext, id: u64) {
    cx.update(|cx| subscribe(URL, project(id), cx));
    cx.run_until_parked();
}

pub(super) fn unsubscribe_from(cx: &mut TestAppContext, id: u64) {
    cx.update(|cx| unsubscribe(URL, id, cx));
    cx.run_until_parked();
}

#[gpui::test]
fn removing_the_token_leaves_no_count(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    let dir = count_one(cx, &server, "count-no-token");
    cx.update(|cx| gitlab_token::remove(URL, cx));
    cx.run_until_parked();
    assert_eq!(count(cx), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn unsubscribing_leaves_no_count_and_forgets_what_was_seen(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    let dir = count_one(cx, &server, "count-unsubscribed");
    unsubscribe_from(cx, 3);
    assert_eq!(count(cx), 0);

    // Subscribed again: listed as at first sight, not as news since.
    server.reply(
        &path(3),
        list(&[merge_request(1, 2, false), merge_request(2, 2, false)]),
    );
    subscribe_to(cx, 3);
    assert_eq!(shown(cx).sections.to_review.len(), 2);
    assert_eq!((raised(cx).0, count(cx)), (1, 0), "only the first alert");
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn subscribing_forgets_what_another_instance_kept_of_the_project(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    let dir = count_one(cx, &server, "count-resubscribed");
    let file = dir.join("merge_requests.json");
    let kept = std::fs::read(&file).unwrap();
    unsubscribe_from(cx, 3);
    // The other instance, still with the old settings, checks and saves the project again.
    std::fs::write(&file, kept).unwrap();

    server.reply(
        &path(3),
        list(&[merge_request(1, 2, false), merge_request(2, 2, false)]),
    );
    subscribe_to(cx, 3);
    assert_eq!((raised(cx).0, count(cx)), (1, 0), "only the first alert");
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn a_subscription_made_in_another_instance_keeps_what_it_saw(cx: &mut TestAppContext) {
    let server = setup(cx, &[3]);
    let dir = count_one(cx, &server, "count-other-instance");
    let (seen, settings) = (dir.join("merge_requests.json"), dir.join("settings.json"));
    let kept = std::fs::read(&seen).unwrap();
    unsubscribe_from(cx, 3);
    cx.update(|cx| settings_file::save_to_for_test(settings.clone(), cx));
    cx.run_until_parked();
    assert_eq!(count(cx), 0);

    // The other instance subscribes and finds the merge request new.
    let mut other = workspace_model::SettingsFile::load(settings);
    other
        .update(|settings| settings.gitlab_subscriptions.subscribe(URL, project(3)))
        .unwrap();
    std::fs::write(&seen, kept).unwrap();

    // Opening the settings page here reads the file again.
    cx.update(settings_file::reload);
    cx.run_until_parked();
    assert_eq!(shown(cx).sections.to_review.len(), 1, "polled here too");
    assert_eq!(count(cx), 1, "still new");
    let _ = std::fs::remove_dir_all(&dir);
}
