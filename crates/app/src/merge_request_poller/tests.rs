use std::collections::HashMap;
use std::sync::Mutex;

use gpui_kit::TestAppContext;
use workspace_model::FeatureSwitch;
use workspace_model::gitlab::connection::{Headers, HttpOutcome};
use workspace_model::gitlab::merge_requests::CheckInterval;

use super::*;
use crate::gitlab_connection::GitLabFetch;
use crate::gitlab_token::CredentialStore;
use crate::gitlab_token::tests::MemoryStore;

const URL: &str = "https://gitlab.example.com";
const TOKEN: &str = "glpat-secret";
const USER: &str = r#"{"id":1,"username":"ada","name":"Ada"}"#;
const FIVE_MINUTES: Duration = Duration::from_secs(300);

/// GitLab's answers by path (404 otherwise), changed as a test goes, and the paths asked.
#[derive(Clone, Default)]
struct Server {
    replies: Arc<Mutex<HashMap<String, HttpOutcome>>>,
    requests: Arc<Mutex<Vec<String>>>,
}

impl Server {
    fn reply(&self, path: &str, outcome: HttpOutcome) {
        self.replies
            .lock()
            .unwrap()
            .insert(path.to_owned(), outcome);
    }

    /// The paths asked since the last call.
    fn take(&self) -> Vec<String> {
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

fn status(status: u16) -> HttpOutcome {
    HttpOutcome::Answer {
        status,
        body: String::new(),
        headers: Headers::default(),
    }
}

fn ok(body: &str) -> HttpOutcome {
    HttpOutcome::Answer {
        status: 200,
        body: body.to_owned(),
        headers: Headers::default(),
    }
}

fn merge_request(iid: u64, author: u64, draft: bool) -> String {
    format!(
        r#"{{"iid":{iid},"title":"MR {iid}","web_url":"{URL}/g/a/-/merge_requests/{iid}",
            "author":{{"id":{author},"name":"User {author}"}},"draft":{draft},
            "created_at":"2026-12-01T10:00:00Z","updated_at":"2026-12-0{iid}T10:00:00Z"}}"#
    )
}

fn list(requests: &[String]) -> HttpOutcome {
    ok(&format!("[{}]", requests.join(",")))
}

fn project(id: u64) -> Project {
    Project {
        id,
        path: format!("group/p{id}"),
    }
}

fn path(id: u64) -> String {
    merge_requests::list_path(id, 1)
}

/// Settings with `URL`, the switch on and `projects` subscribed; the token stored and read;
/// GitLab answering the user and an empty list for each project.
fn setup(cx: &mut TestAppContext, projects: &[u64]) -> Server {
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
        let store = Arc::new(MemoryStore::default());
        store.write(URL, TOKEN).unwrap();
        cx.set_global(GitLabTokens::with_store(store));
        cx.set_global(GitLabFetch(server.fetch()));
        gitlab_token::read_once(URL, cx);
    });
    cx.run_until_parked();
    server
}

fn start_polling(cx: &mut TestAppContext) {
    cx.update(start);
    cx.run_until_parked();
}

fn advance(cx: &mut TestAppContext, by: Duration) {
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
fn nothing_is_polled_before_the_page_opens_then_it_polls_at_once_and_every_interval(
    cx: &mut TestAppContext,
) {
    let server = setup(cx, &[3]);
    advance(cx, FIVE_MINUTES * 2);
    assert!(server.take().is_empty(), "the page never opened");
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
    assert!(!shown(cx).refreshing, "the busy state ends");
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
